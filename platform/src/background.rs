// SPDX-License-Identifier: MIT
//! Smoothing away from the frame (docs/PLAN.md, "Tiles as textures"): the textures a frame lacks
//! beyond its own time ([`crate::atlas::SMOOTH_TIME`]) go out as jobs, are smoothed on other
//! threads (the window's [`Pool`], the page's web workers) and come back to the atlas, which
//! draws them plain meanwhile. What is smoothed and shown in more than one frame is kept in a
//! cache on disk, so it is read back the next time, also in later runs.

use crate::tiles::{self, Px, Texture, PATCH};
use rc_hw::tiles::TileKey;

/// Bumped when a smoothed texture would come out otherwise (the scaler, the patch): a cache of
/// older textures is started anew.
pub const CACHE_VERSION: u32 = 1;

/// A texture to smooth: the tile with its patch, at a factor. `ticket` names it to the atlas,
/// `frame` is when it was asked for (a job too old to matter any more is dropped), `priority` 0
/// for the objects' textures, 1 for the background's (the objects' go first).
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub ticket: u32,
    pub frame: u64,
    pub priority: u8,
    pub factor: u8,
    pub key: TileKey,
    pub patch: Option<Vec<Px>>,
}

/// A job's bytes without its patch ([`Job::to_bytes`]).
const JOB_HEAD: usize = 4 + 8 + 4 + 16 + 16;
const PATCH_BYTES: usize = PATCH * PATCH * 4;

impl Job {
    /// The texture, smoothed.
    pub fn run(&self) -> Texture {
        tiles::smoothed(usize::from(self.factor), &self.key, self.patch.as_deref())
    }

    /// The texture's name in the cache: everything it is made from (FNV-1a, 64 bits).
    pub fn cache_key(&self) -> u64 {
        let mut h = Fnv::default();
        h.add(&CACHE_VERSION.to_le_bytes());
        h.add(&[self.factor, u8::from(self.key.transparent)]);
        h.add(&self.key.data);
        for c in self.key.colors {
            h.add(&c.to_le_bytes());
        }
        match &self.patch {
            Some(p) => {
                h.add(&[1]);
                for px in p {
                    h.add(px);
                }
            }
            None => h.add(&[0]),
        }
        h.0
    }

    /// The job as bytes (for the page's workers): ticket, frame, priority, factor, whether a
    /// patch follows, transparency, the tile's 16 bytes, its four colours, then the patch.
    pub fn to_bytes(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.ticket.to_le_bytes());
        out.extend_from_slice(&self.frame.to_le_bytes());
        out.extend_from_slice(&[
            self.priority,
            self.factor,
            u8::from(self.patch.is_some()),
            u8::from(self.key.transparent),
        ]);
        out.extend_from_slice(&self.key.data);
        for c in self.key.colors {
            out.extend_from_slice(&c.to_le_bytes());
        }
        if let Some(p) = &self.patch {
            for px in p {
                out.extend_from_slice(px);
            }
        }
    }

    /// A job from [`Job::to_bytes`], and how many bytes it took.
    pub fn from_bytes(b: &[u8]) -> Option<(Job, usize)> {
        let head = b.get(..JOB_HEAD)?;
        let u32_at = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap());
        let has_patch = head[14] != 0;
        let len = JOB_HEAD + if has_patch { PATCH_BYTES } else { 0 };
        let patch = if has_patch {
            let p = b.get(JOB_HEAD..len)?;
            Some(p.as_chunks::<4>().0.to_vec())
        } else {
            None
        };
        let factor = head[13];
        if !(tiles::MIN_FACTOR..=tiles::MAX_FACTOR).contains(&usize::from(factor)) {
            return None;
        }
        Some((
            Job {
                ticket: u32_at(0),
                frame: u64::from_le_bytes(head[4..12].try_into().unwrap()),
                priority: head[12],
                factor,
                key: TileKey {
                    data: head[16..32].try_into().unwrap(),
                    colors: [u32_at(32), u32_at(36), u32_at(40), u32_at(44)],
                    transparent: head[15] != 0,
                },
                patch,
            },
            len,
        ))
    }
}

/// FNV-1a, 64 bits: the same on every platform and in every build (the cache outlives them).
#[derive(Clone, Copy)]
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
}

/// How many frames a job may wait: one asked for longer ago is dropped (the screen moved on; the
/// atlas asks again if the texture is still wanted).
pub const STALE_FRAMES: u64 = 120;

#[cfg(not(target_family = "wasm"))]
pub use native::{Cache, Pool};

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::{Job, STALE_FRAMES};
    use crate::tiles::Texture;
    use std::collections::{BinaryHeap, HashMap};
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Condvar, Mutex, RwLock};
    use std::thread::JoinHandle;

    /// The cache file's first bytes, then [`super::CACHE_VERSION`]; then the textures, each its
    /// key, its length and its RGBA deflated.
    const MAGIC: &[u8; 8] = b"WL3TILES";
    const HEADER: u64 = 12;
    /// The cache stops growing here (a phone's storage).
    pub const CACHE_MAX: u64 = 256 << 20;

    /// Smoothed textures on disk: an index in memory (key: where, how long), the file appended
    /// to by one writer at a time and read by each worker through its own handle.
    pub struct Cache {
        path: PathBuf,
        index: RwLock<HashMap<u64, (u64, u32)>>,
        writer: Mutex<Option<(File, u64)>>,
    }

    impl Cache {
        /// The cache at `path`: read, or begun anew when missing, of another version or cut off
        /// (a run that ended while writing: what came before stays).
        pub fn open(path: &Path) -> std::io::Result<Cache> {
            let mut index = HashMap::new();
            let mut end = HEADER;
            let mut f = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)?;
            let mut head = [0u8; HEADER as usize];
            let fits = f.read_exact(&mut head).is_ok()
                && &head[..8] == MAGIC
                && head[8..12] == super::CACHE_VERSION.to_le_bytes();
            if fits {
                let len = f.metadata()?.len();
                let mut r = std::io::BufReader::new(&mut f);
                let mut entry = [0u8; 12];
                while end + 12 <= len && r.read_exact(&mut entry).is_ok() {
                    let key = u64::from_le_bytes(entry[..8].try_into().unwrap());
                    let n = u32::from_le_bytes(entry[8..].try_into().unwrap());
                    if end + 12 + u64::from(n) > len {
                        break;
                    }
                    index.insert(key, (end + 12, n));
                    end += 12 + u64::from(n);
                    r.seek_relative(i64::from(n))?;
                }
            }
            if !fits {
                f.set_len(0)?;
                f.seek(SeekFrom::Start(0))?;
                f.write_all(MAGIC)?;
                f.write_all(&super::CACHE_VERSION.to_le_bytes())?;
            }
            f.set_len(end)?;
            f.seek(SeekFrom::Start(end))?;
            Ok(Cache {
                path: path.to_path_buf(),
                index: RwLock::new(index),
                writer: Mutex::new(Some((f, end))),
            })
        }

        /// How many textures it holds.
        pub fn len(&self) -> usize {
            self.index.read().unwrap().len()
        }

        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// A reading handle (one a worker).
        pub fn reader(&self) -> Option<File> {
            File::open(&self.path).ok()
        }

        /// The texture `key`, `side` pixels a side, if kept.
        pub fn load(&self, reader: &mut File, key: u64, side: usize) -> Option<Texture> {
            let (at, n) = *self.index.read().unwrap().get(&key)?;
            let mut packed = vec![0u8; n as usize];
            reader.seek(SeekFrom::Start(at)).ok()?;
            reader.read_exact(&mut packed).ok()?;
            let raw = miniz_oxide::inflate::decompress_to_vec(&packed).ok()?;
            if raw.len() != side * side * 4 {
                return None;
            }
            Some(Texture {
                size: side,
                pixels: raw.as_chunks::<4>().0.to_vec(),
            })
        }

        /// Keeps `t` as `key` (unless kept already, or the cache is full).
        pub fn store(&self, key: u64, t: &Texture) {
            if self.index.read().unwrap().contains_key(&key) {
                return;
            }
            let raw: Vec<u8> = t.pixels.iter().flatten().copied().collect();
            let packed = miniz_oxide::deflate::compress_to_vec(&raw, 3);
            let mut entry = Vec::with_capacity(12 + packed.len());
            entry.extend_from_slice(&key.to_le_bytes());
            entry.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            entry.extend_from_slice(&packed);
            let mut w = self.writer.lock().unwrap();
            let Some((f, end)) = w.as_mut() else { return };
            if *end + entry.len() as u64 > CACHE_MAX {
                return;
            }
            if f.write_all(&entry).is_err() {
                // A full disk, say: no more writing this run.
                *w = None;
                return;
            }
            self.index
                .write()
                .unwrap()
                .insert(key, (*end + 12, packed.len() as u32));
            *end += entry.len() as u64;
        }
    }

    /// A job in the queue: the objects' before the background's, of those the newest first (the
    /// picture now matters more than one gone by).
    struct Queued(Job);

    impl Ord for Queued {
        fn cmp(&self, o: &Queued) -> std::cmp::Ordering {
            (std::cmp::Reverse(self.0.priority), self.0.ticket)
                .cmp(&(std::cmp::Reverse(o.0.priority), o.0.ticket))
        }
    }
    impl PartialOrd for Queued {
        fn partial_cmp(&self, o: &Queued) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl PartialEq for Queued {
        fn eq(&self, o: &Queued) -> bool {
            self.cmp(o).is_eq()
        }
    }
    impl Eq for Queued {}

    #[derive(Default)]
    struct Work {
        jobs: BinaryHeap<Queued>,
        stores: Vec<(u64, Texture)>,
        quit: bool,
    }

    struct Shared {
        work: Mutex<Work>,
        wake: Condvar,
        done: Mutex<Vec<(u32, Option<Texture>)>>,
        now: AtomicU64,
        cache: Option<Cache>,
    }

    /// Worker threads that smooth jobs (and keep them in the cache): the window's background.
    pub struct Pool {
        shared: Arc<Shared>,
        workers: Vec<JoinHandle<()>>,
    }

    impl Pool {
        /// `threads` workers, with the cache at `cache` (none: no cache).
        pub fn new(threads: usize, cache: Option<&Path>) -> Pool {
            let cache = cache.and_then(|p| match Cache::open(p) {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("tile cache {}: {e}", p.display());
                    None
                }
            });
            let shared = Arc::new(Shared {
                work: Mutex::new(Work::default()),
                wake: Condvar::new(),
                done: Mutex::new(Vec::new()),
                now: AtomicU64::new(0),
                cache,
            });
            let workers = (0..threads.max(1))
                .map(|_| {
                    let s = shared.clone();
                    std::thread::spawn(move || work(&s))
                })
                .collect();
            Pool { shared, workers }
        }

        /// The threads a pool of this machine gets: every core but the game's, at most 8 (on a
        /// phone 4: its other cores are small ones, and the renderer and the sound want theirs).
        pub fn threads() -> usize {
            let most = if cfg!(target_os = "android") { 4 } else { 8 };
            std::thread::available_parallelism()
                .map_or(1, |n| n.get().saturating_sub(1).clamp(1, most))
        }

        /// How many textures the cache holds (none without one).
        pub fn cached(&self) -> usize {
            self.shared.cache.as_ref().map_or(0, Cache::len)
        }

        /// Jobs to smooth and textures smoothed elsewhere to keep, as of frame `now`.
        pub fn submit(&self, jobs: Vec<Job>, stores: Vec<(u64, Texture)>, now: u64) {
            self.shared.now.store(now, Ordering::Relaxed);
            if jobs.is_empty() && stores.is_empty() {
                return;
            }
            let mut w = self.shared.work.lock().unwrap();
            w.jobs.extend(jobs.into_iter().map(Queued));
            if self.shared.cache.is_some() {
                w.stores.extend(stores);
            }
            drop(w);
            self.shared.wake.notify_all();
        }

        /// The jobs done since: each ticket with its texture (none: dropped, too old).
        pub fn finished(&self) -> Vec<(u32, Option<Texture>)> {
            std::mem::take(&mut *self.shared.done.lock().unwrap())
        }

        /// Drops the jobs not begun (the atlas started over).
        pub fn forget(&self) {
            self.shared.work.lock().unwrap().jobs.clear();
        }
    }

    impl Drop for Pool {
        fn drop(&mut self) {
            self.shared.work.lock().unwrap().quit = true;
            self.shared.wake.notify_all();
            for w in self.workers.drain(..) {
                let _ = w.join();
            }
        }
    }

    enum Item {
        Job(Job),
        Store(u64, Texture),
    }

    fn work(s: &Shared) {
        let mut reader = s.cache.as_ref().and_then(Cache::reader);
        loop {
            let item = {
                let mut w = s.work.lock().unwrap();
                loop {
                    if w.quit {
                        return;
                    }
                    if let Some(Queued(j)) = w.jobs.pop() {
                        break Item::Job(j);
                    }
                    if let Some((k, t)) = w.stores.pop() {
                        break Item::Store(k, t);
                    }
                    w = s.wake.wait(w).unwrap();
                }
            };
            match item {
                Item::Job(j) => {
                    if j.frame + STALE_FRAMES < s.now.load(Ordering::Relaxed) {
                        s.done.lock().unwrap().push((j.ticket, None));
                        continue;
                    }
                    let key = j.cache_key();
                    let side = 8 * usize::from(j.factor);
                    let kept = match (&s.cache, reader.as_mut()) {
                        (Some(c), Some(r)) => c.load(r, key, side),
                        _ => None,
                    };
                    // Kept by the atlas's word only (`stores`): a texture a frame long (a fade's
                    // step) is not worth the room.
                    let t = kept.unwrap_or_else(|| j.run());
                    s.done.lock().unwrap().push((j.ticket, Some(t)));
                }
                Item::Store(k, t) => {
                    if let Some(c) = &s.cache {
                        c.store(k, &t);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(ticket: u32, patch: bool) -> Job {
        Job {
            ticket,
            frame: 7,
            priority: 1,
            factor: 4,
            key: TileKey {
                data: [
                    0x3c, 0x42, 0x81, 0x81, 0x81, 0x81, 0x42, 0x3c, 0, 0xff, 0, 0xff, 0, 0xff, 0,
                    0xff,
                ],
                colors: [0xffffff, 0xaaaaaa, 0x555555, 0],
                transparent: true,
            },
            patch: patch.then(|| (0..PATCH * PATCH).map(|i| [i as u8, 0, 255, 255]).collect()),
        }
    }

    #[test]
    fn a_job_survives_its_bytes() {
        for patch in [false, true] {
            let j = job(42, patch);
            let mut b = Vec::new();
            j.to_bytes(&mut b);
            let (back, n) = Job::from_bytes(&b).unwrap();
            assert_eq!(n, b.len());
            assert_eq!(back, j);
            assert_eq!(back.cache_key(), j.cache_key());
        }
        assert_ne!(job(1, false).cache_key(), job(1, true).cache_key());
        assert_eq!(
            job(1, true).cache_key(),
            job(2, true).cache_key(),
            "the ticket is no part"
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn the_pool_smooths_and_the_cache_keeps_it_across_runs() {
        let dir = std::env::temp_dir().join(format!("wl3-tile-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tiles.cache");
        let j = job(5, true);
        let want = j.run();
        let wait = |p: &Pool| loop {
            let f = p.finished();
            if !f.is_empty() {
                return f;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        {
            let p = Pool::new(2, Some(&path));
            assert_eq!(p.cached(), 0);
            p.submit(vec![j.clone()], Vec::new(), 7);
            let f = wait(&p);
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].0, 5);
            assert_eq!(f[0].1.as_ref().unwrap().pixels, want.pixels);
            assert_eq!(p.cached(), 0, "kept only when the atlas says so");
            p.submit(Vec::new(), vec![(j.cache_key(), want.clone())], 8);
            while p.cached() == 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        // A later run reads it back (the same pixels), and a cut-off end is dropped.
        let len = std::fs::metadata(&path).unwrap().len();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[1, 2, 3])
            .unwrap();
        let c = Cache::open(&path).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        let mut r = c.reader().unwrap();
        let back = c.load(&mut r, j.cache_key(), 32).unwrap();
        assert_eq!(back.pixels, want.pixels);
        // A job too old is dropped, not smoothed.
        let p = Pool::new(1, None);
        p.submit(vec![job(9, false)], Vec::new(), 7 + STALE_FRAMES + 1);
        let f = wait(&p);
        assert_eq!((f.len(), f[0].0, f[0].1.is_none()), (1, 9, true));
        drop(c);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(not(target_family = "wasm"))]
    use std::io::Write;
}
