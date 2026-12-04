// SPDX-License-Identifier: MIT
//! The tile textures' atlas, without a graphics API: which texture sits in which slot, which
//! slots a frame needs uploaded, and the quads to draw with their atlas coordinates. The SDL
//! window and the browser's WebGL draw from it alike (docs/PLAN.md, "Tiles as textures").

use crate::background::Job;
use crate::tiles::{self, Px, Quad, Texture, Textures};
use rc_hw::tiles::{TileFrame, TileKey};
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;

/// The atlas's maps by texture, with the tile layer's fast hash (SipHash cost the frame's quads
/// a lookup each several times over).
type Fast = BuildHasherDefault<rc_hw::tiles::KeyHasher>;

/// The largest atlas made (a side, in pixels): every graphics API the window and the page use
/// takes textures this large.
pub const MAX_SIZE: usize = 4096;

/// The time, where there is a clock (not in the browser's WebAssembly, whose `Instant` panics).
#[derive(Clone, Copy)]
struct Clock(#[cfg(not(target_family = "wasm"))] std::time::Instant);

impl Clock {
    fn now() -> Clock {
        Clock(
            #[cfg(not(target_family = "wasm"))]
            std::time::Instant::now(),
        )
    }

    /// Seconds since `now`, where measured.
    fn elapsed(&self) -> Option<f32> {
        #[cfg(not(target_family = "wasm"))]
        return Some(self.0.elapsed().as_secs_f32());
        #[cfg(target_family = "wasm")]
        None
    }
}

/// A tile's texture: the tile, and the hash of its patch when smoothed in context (else 0).
type TextureId = (TileKey, u64);

/// Where a quad's texture comes from: its tile (with its patch when smoothed), or a line of text.
enum Source {
    Tile(Option<Vec<tiles::Px>>),
    Text(crate::text::TileText),
}

/// A frame's drawing: the textures to upload first (slot, [`Atlas::slot`] a side, RGBA), then the
/// quads (in the frame's pixels) and the slot each samples.
pub struct Prepared {
    pub uploads: Vec<(u32, tiles::Texture)>,
    pub quads: Vec<(Quad, u32)>,
}

/// The time a frame may spend smoothing textures (`tiles = smooth`), in seconds: the textures
/// beyond it are drawn plain this frame (a tile left out would leave a hole: an object gone for
/// a moment, the background's quads covering it) and smoothed in the frames after, so a new
/// screen or a fade (every tile in new colours each step) does not hold up a frame. A frame
/// usually lacks a few textures, well within it.
pub const SMOOTH_TIME: f32 = 0.002;

/// Textures smoothed a frame at the least, and where the time is not measured (the browser's
/// WebAssembly: one thread, about 0.2 ms a texture at the page's largest factor).
const SMOOTH_MIN: usize = 8;
const SMOOTH_UNMEASURED: usize = 12;

/// Slots of `slot` pixels in a square of `size`: as many as a power of two from 1024 to
/// [`MAX_SIZE`] holds with up to 64 a row (4096 slots; a frame needs a few hundred, and what
/// stays in the atlas is not made again when it comes back).
pub struct Atlas {
    slot: usize,
    size: usize,
    slots: HashMap<TextureId, u32, Fast>,
    slot_ids: Vec<Option<TextureId>>,
    slot_used: Vec<u64>,
    free_slots: Vec<u32>,
    frames: u64,
    /// What smoothing a texture took lately (seconds, measured over the frames' batches).
    smooth_cost: f32,
    /// Textures in the atlas drawn plain for now, still to be smoothed.
    plain_for_now: HashSet<TextureId, Fast>,
    /// Every texture smoothed in its frame, whatever the time (tests: the same output each run).
    no_time_limit: bool,
    /// Whether textures beyond the frame's time go out as jobs ([`Atlas::take_jobs`]) to be
    /// smoothed elsewhere and come back ([`Atlas::deliver`]); without, the frames after smooth
    /// them in their own time.
    background: bool,
    jobs: Vec<Job>,
    /// Textures smoothed here, to be kept in the background's cache (its key, the texture).
    stores: Vec<(u64, Texture)>,
    /// The jobs out, by ticket, and the ticket of each texture out.
    pending: HashMap<u32, Pending>,
    pending_ids: HashMap<TextureId, u32, Fast>,
    next_ticket: u32,
    /// Textures come back from the background, to upload with the next frame's.
    delivered: Vec<(u32, Texture)>,
    /// A smoothed texture of each shape lately made, with its colours: recoloured, it stands in
    /// for one of the same shape in colours close by until that is smoothed (a fade's next step).
    shapes: HashMap<u64, (Vec<Px>, std::sync::Arc<Texture>), Fast>,
    /// Textures smoothed lately, not kept yet: kept in the cache (`stores`) when a later frame
    /// shows them too, else forgotten (a fade's step, gone the next frame). When made, the
    /// cache's key, the texture.
    fresh: HashMap<TextureId, (u64, u64, Texture), Fast>,
}

/// A job out: its texture, when it was asked for, its shape, and its key in the cache (none
/// with a pack).
struct Pending {
    id: TextureId,
    frame: u64,
    shape: Option<(u64, Vec<Px>)>,
    cache_key: Option<u64>,
}

/// How far (each channel, 0–255) a stand-in's colours may lie from the texture's: six steps of
/// the Color Game Boy's 32 levels, a fade's step or a few. Recoloured, it has the texture's
/// colours; only the smoothing's decisions (which colours count as different) are its own.
const STAND_IN_NEAR: u8 = 48;
/// The memory the stand-ins' textures may take (the map starts over beyond).
const SHAPES_BYTES: usize = 48 << 20;

/// A patch's shape and colours: its pixels as the order their colours first appear in, with the
/// tile (and its transparency), hashed; and those colours. None with too many colours.
fn shape_of(key: &TileKey, patch: &[Px]) -> Option<(u64, Vec<Px>)> {
    let mut colours: Vec<Px> = Vec::with_capacity(8);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |b: u8| h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    for &b in &key.data {
        add(b);
    }
    add(u8::from(key.transparent));
    for px in patch {
        let i = match colours.iter().position(|c| c == px) {
            Some(i) => i,
            None if colours.len() < 16 => {
                colours.push(*px);
                colours.len() - 1
            }
            None => return None,
        };
        add(i as u8);
    }
    Some((h, colours))
}

/// `t` (smoothed in colours `from`) in colours `to` (the same number, each for each): every
/// channel mapped through the pairs, between them in proportion, beyond them towards black or
/// white as the nearest pair goes. A fade's step this way has its own colours, and the blends
/// between them about where its own smoothing would put them.
fn recolour(t: &Texture, from: &[Px], to: &[Px]) -> Texture {
    let mut maps = [[0u8; 256]; 4];
    for (c, map) in maps.iter_mut().enumerate() {
        // Transparent colours have no colour to map (their channels are 0).
        let mut pairs: Vec<(u8, u8)> = from
            .iter()
            .zip(to)
            .filter(|(a, _)| c == 3 || a[3] != 0)
            .map(|(a, b)| (a[c], b[c]))
            .collect();
        pairs.sort_unstable();
        pairs.dedup_by_key(|p| p.0);
        for (v, m) in map.iter_mut().enumerate() {
            let v = v as f32;
            let mapped = match pairs.iter().position(|&(a, _)| f32::from(a) >= v) {
                _ if pairs.is_empty() => v,
                Some(0) => {
                    let (a, b) = pairs[0];
                    if a == 0 {
                        f32::from(b)
                    } else {
                        v * f32::from(b) / f32::from(a)
                    }
                }
                Some(i) => {
                    let ((a0, b0), (a1, b1)) = (pairs[i - 1], pairs[i]);
                    let k = (v - f32::from(a0)) / (f32::from(a1) - f32::from(a0)).max(1.0);
                    f32::from(b0) + (f32::from(b1) - f32::from(b0)) * k
                }
                None => {
                    let (a, b) = pairs[pairs.len() - 1];
                    if a == 255 {
                        f32::from(b)
                    } else {
                        f32::from(b)
                            + (v - f32::from(a)) * (255.0 - f32::from(b)) / (255.0 - f32::from(a))
                    }
                }
            };
            *m = mapped.round().clamp(0.0, 255.0) as u8;
        }
    }
    Texture {
        size: t.size,
        pixels: t
            .pixels
            .iter()
            .map(|p| {
                [
                    maps[0][usize::from(p[0])],
                    maps[1][usize::from(p[1])],
                    maps[2][usize::from(p[2])],
                    p[3],
                ]
            })
            .collect(),
    }
}

/// Whether colours `b` lie within [`STAND_IN_NEAR`] of `a`, each to each.
fn near(a: &[Px], b: &[Px]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.iter()
                .zip(y)
                .all(|(p, q)| p.abs_diff(*q) <= STAND_IN_NEAR)
        })
}

impl Default for Atlas {
    fn default() -> Atlas {
        Atlas::new(32)
    }
}

impl Atlas {
    /// An empty atlas for textures `slot` pixels a side (at most `MAX_SIZE / 32`).
    pub fn new(slot: usize) -> Atlas {
        let slot = slot.clamp(8, MAX_SIZE / 32);
        let size = (slot * 64).next_power_of_two().clamp(1024, MAX_SIZE);
        let n = ((size / slot) * (size / slot)) as u32;
        Atlas {
            slot,
            size,
            slots: HashMap::default(),
            slot_ids: vec![None; n as usize],
            slot_used: vec![0; n as usize],
            free_slots: (0..n).rev().collect(),
            frames: 0,
            smooth_cost: 0.0,
            plain_for_now: HashSet::default(),
            no_time_limit: false,
            background: false,
            jobs: Vec::new(),
            stores: Vec::new(),
            pending: HashMap::new(),
            pending_ids: HashMap::default(),
            next_ticket: 0,
            delivered: Vec::new(),
            shapes: HashMap::default(),
            fresh: HashMap::default(),
        }
    }

    /// Textures beyond the frame's time are smoothed in the background from now on: the caller
    /// takes the jobs after each frame ([`Atlas::take_jobs`]) and hands back what is done
    /// ([`Atlas::deliver`]).
    pub fn in_background(&mut self) {
        self.background = true;
    }

    /// The frames prepared (the jobs' clock; it starts over with the atlas).
    pub fn frame(&self) -> u64 {
        self.frames
    }

    /// The jobs asked for since, and the textures smoothed here to keep in the cache (its key).
    pub fn take_jobs(&mut self) -> (Vec<Job>, Vec<(u64, Texture)>) {
        (
            std::mem::take(&mut self.jobs),
            std::mem::take(&mut self.stores),
        )
    }

    /// A job done: its texture into the atlas, uploaded with the next frame (none: dropped, as
    /// too old; asked for again if still wanted). A ticket from before the atlas started over,
    /// or a texture of another size, is ignored.
    pub fn deliver(&mut self, ticket: u32, t: Option<Texture>) {
        let Some(p) = self.pending.remove(&ticket) else {
            return;
        };
        self.pending_ids.remove(&p.id);
        let Some(t) = t.filter(|t| t.size == self.slot) else {
            return;
        };
        if let Some(k) = p.cache_key {
            self.fresh.insert(p.id, (self.frames, k, t.clone()));
        }
        let noted = p.shape.map(|(shape, colours)| (shape, colours, t.clone()));
        match self.slots.get(&p.id).copied() {
            Some(s) if self.plain_for_now.remove(&p.id) => self.delivered.push((s, t)),
            // Smoothed here meanwhile.
            Some(_) => return,
            None => match self.try_take_slot(p.id) {
                Some(s) => self.delivered.push((s, t)),
                None => return,
            },
        }
        if let Some((shape, colours, t)) = noted {
            self.note_shape(shape, colours, t);
        }
    }

    /// A smoothed texture of `shape` (which stands in for its kind, recoloured).
    fn note_shape(&mut self, shape: u64, colours: Vec<Px>, t: Texture) {
        let most = (SHAPES_BYTES / (t.pixels.len() * 4).max(1)).max(64);
        if self.shapes.len() >= most {
            self.shapes.clear();
        }
        self.shapes.insert(shape, (colours, std::sync::Arc::new(t)));
    }

    /// A smoothed texture of the same shape in colours close by, recoloured to `key`'s with
    /// `patch`: drawn instead until that is smoothed.
    fn stand_in(&self, key: &TileKey, patch: &[Px]) -> Option<Texture> {
        let (shape, colours) = shape_of(key, patch)?;
        let (theirs, t) = self.shapes.get(&shape)?;
        if !near(&colours, theirs) {
            return None;
        }
        Some(recolour(t, theirs, &colours))
    }

    /// Every texture smoothed in the frame that needs it, however long it takes: the atlas's
    /// output then depends on the frames only (to compare builds).
    pub fn without_time_limit(&mut self) {
        self.no_time_limit = true;
    }

    /// A texture's side.
    pub fn slot(&self) -> usize {
        self.slot
    }

    /// The atlas's side.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Forgets every texture (the textures' source changed: mode or pack).
    pub fn clear(&mut self) {
        *self = self.anew(self.slot);
    }

    /// An empty atlas for `slot`, keeping how it smooths.
    fn anew(&self, slot: usize) -> Atlas {
        Atlas {
            no_time_limit: self.no_time_limit,
            background: self.background,
            // Tickets out before stay unknown (their textures are of the old kind).
            next_ticket: self.next_ticket,
            ..Atlas::new(slot)
        }
    }

    /// Textures `slot` a side from now on: when that changes, the atlas starts over (and may
    /// change its size: the texture behind it is made again). Whether it changed.
    pub fn set_slot(&mut self, slot: usize) -> bool {
        if slot == self.slot {
            return false;
        }
        *self = self.anew(slot);
        true
    }

    /// A slot's top left in the atlas, in pixels.
    pub fn slot_origin(&self, s: u32) -> (usize, usize) {
        let row = self.size / self.slot;
        (
            (s as usize % row) * self.slot,
            (s as usize / row) * self.slot,
        )
    }

    /// A free slot. When there is none, the slots no quad of this frame or the one before drew
    /// are given up (their textures are made again if they come back); if that frees none, those
    /// of the frame before too. A slot this frame uses always stays.
    fn free_slot(&mut self) -> Option<u32> {
        for keep in [1, 0] {
            if !self.free_slots.is_empty() {
                break;
            }
            for s in 0..self.slot_used.len() {
                if self.slot_used[s] + keep < self.frames {
                    if let Some(id) = self.slot_ids[s].take() {
                        self.slots.remove(&id);
                        self.plain_for_now.remove(&id);
                    }
                    self.free_slots.push(s as u32);
                }
            }
        }
        self.free_slots.pop()
    }

    /// Textures to smooth this frame: what [`SMOOTH_TIME`] allows at the cost measured lately.
    fn smooth_budget(&self) -> usize {
        if self.no_time_limit {
            return usize::MAX;
        }
        if cfg!(target_family = "wasm") || self.smooth_cost <= 0.0 {
            return SMOOTH_UNMEASURED;
        }
        ((SMOOTH_TIME / self.smooth_cost) as usize).clamp(SMOOTH_MIN, 1024)
    }

    /// A batch of `n` textures smoothed since `start`: the cost a texture, averaged over the
    /// batches (a few textures alone say little: threads take many at once).
    fn measured(&mut self, start: Clock, n: usize) {
        if n < 4 {
            return;
        }
        if let Some(t) = start.elapsed() {
            let each = t / n as f32;
            self.smooth_cost = if self.smooth_cost <= 0.0 {
                each
            } else {
                self.smooth_cost * 0.75 + each * 0.25
            };
        }
    }

    /// A free slot for `id`'s texture, used this frame.
    fn take_slot(&mut self, id: TextureId) -> u32 {
        // A frame needs far fewer slots than there are.
        self.try_take_slot(id).expect("a free slot in the atlas")
    }

    /// As [`Atlas::take_slot`], none when every slot is in this frame's use.
    fn try_take_slot(&mut self, id: TextureId) -> Option<u32> {
        let s = self.free_slot()?;
        self.slots.insert(id, s);
        self.slot_ids[s as usize] = Some(id);
        self.slot_used[s as usize] = self.frames;
        Some(s)
    }

    /// The frame's quads, background then objects, and the textures they lack.
    /// The textures' size is the atlas's slot: when it changed (another factor), the atlas
    /// starts over first, and the caller's texture must be made again at [`Atlas::size`].
    pub fn prepare(&mut self, frame: &TileFrame, textures: &mut Textures) -> Prepared {
        self.set_slot(textures.slot());
        // Smoothing: whole tiles with their surroundings in their layer, so no seams.
        let smooth = textures.mode() == tiles::Mode::Smooth;
        self.frames += 1;
        // Jobs out too long (lost, or dropped unanswered) are asked for again.
        let frames = self.frames;
        let lost: Vec<u32> = self
            .pending
            .iter()
            .filter(|(_, p)| p.frame + 2 * crate::background::STALE_FRAMES < frames)
            .map(|(&t, _)| t)
            .collect();
        for t in lost {
            self.deliver(t, None);
        }
        let mut uploads = std::mem::take(&mut self.delivered);
        // Proportional text drawn again from the outline font: its tiles by their place.
        let lines = textures.text_lines(frame);
        let tile_px = smooth.then(|| tiles::tile_pixels(frame));
        let mut wanted: Vec<(Quad, TextureId, Source)> = Vec::new();
        let mut patch = [[0u8; 4]; tiles::PATCH * tiles::PATCH];
        // Where the objects' quads begin in `wanted`.
        let mut objects_from = 0;
        for (n, layer) in [&frame.bg, &frame.obj].into_iter().enumerate() {
            if n == 1 {
                objects_from = wanted.len();
            }
            let pixels = tile_px.as_deref().map(|t| tiles::layer_pixels_of(t, layer));
            for q in tiles::quads(layer, frame.width) {
                let key = frame.tiles[usize::from(q.tile)];
                let text = (n == 0 && !lines.is_empty() && q.u0 < q.u1 && q.v0 < q.v1)
                    .then(|| {
                        let at = (
                            i32::from(q.x) - q.u0 as i32,
                            i32::from(q.y) - q.v0 as i32,
                            q.tile,
                        );
                        lines.get(&at)
                    })
                    .flatten();
                if let Some(t) = text {
                    wanted.push((q, (key, t.hash()), Source::Text(t.clone())));
                    continue;
                }
                // The patch's hash names the texture; the patch itself is kept only when the
                // texture is still to be made.
                let id = match (&pixels, &tile_px) {
                    (Some(p), Some(t))
                        if tiles::patch_into(
                            &q,
                            p,
                            frame.width,
                            &t[usize::from(q.tile)],
                            &mut patch,
                        ) =>
                    {
                        (key, tiles::patch_hash(&patch))
                    }
                    _ => (key, 0),
                };
                let source = if id.1 != 0
                    && (!self.slots.contains_key(&id) || self.plain_for_now.contains(&id))
                {
                    Source::Tile(Some(patch.to_vec()))
                } else {
                    Source::Tile(None)
                };
                wanted.push((q, id, source));
            }
        }
        // The slots this frame keeps, then the textures it lacks, made together: the objects'
        // first, as smoothing takes them in this order while the time lasts (a scrolling
        // background brings many new tiles a frame, Wario and the enemies few, the same again).
        let mut missing: Vec<(TileKey, Option<Vec<tiles::Px>>)> = Vec::new();
        let mut missing_ids = Vec::new();
        // Whether each is an object's, and out in the background already.
        let mut missing_obj = Vec::new();
        let mut waiting = Vec::new();
        let mut missing_text: Vec<(TextureId, tiles::Texture)> = Vec::new();
        let mut seen: HashSet<TextureId, Fast> = HashSet::default();
        let len = wanted.len();
        // Textures made in a frame before and shown again: worth keeping.
        if !self.fresh.is_empty() {
            for (_, id, _) in &wanted {
                if self.fresh.get(id).is_some_and(|f| f.0 < frames) {
                    let (_, k, t) = self.fresh.remove(id).unwrap();
                    self.stores.push((k, t));
                }
            }
            self.fresh.retain(|_, f| f.0 + 2 >= frames);
        }
        for i in (objects_from..len).chain(0..objects_from) {
            let (_, id, source) = &mut wanted[i];
            let slot = self.slots.get(id).copied();
            if let Some(s) = slot {
                self.slot_used[s as usize] = self.frames;
            }
            // In the atlas plain for now: smoothed when the time allows.
            let again = slot.is_some() && self.plain_for_now.contains(id);
            match slot.filter(|_| !again) {
                Some(_) => {}
                None => {
                    if seen.insert(*id) {
                        match source {
                            Source::Tile(patch) => {
                                missing.push((id.0, patch.take()));
                                missing_ids.push(*id);
                                missing_obj.push(i >= objects_from);
                                waiting.push(self.pending_ids.contains_key(id));
                            }
                            Source::Text(t) => missing_text.push((*id, textures.make_text(t))),
                        }
                    }
                }
            }
        }
        // Those out in the background are not smoothed here again.
        let here: Vec<usize> = (0..missing.len()).filter(|&i| !waiting[i]).collect();
        let mut made: Vec<Option<Texture>> = vec![None; missing.len()];
        if !here.is_empty() {
            let budget = self.smooth_budget();
            let start = Clock::now();
            let todo: Vec<(TileKey, Option<Vec<Px>>)> =
                here.iter().map(|&i| missing[i].clone()).collect();
            for (&i, t) in here.iter().zip(textures.make_some(&todo, budget)) {
                made[i] = t;
            }
            if smooth {
                self.measured(start, here.len().min(budget));
            }
        }
        let background = self.background && smooth;
        let keep = background && !textures.has_pack();
        let factor = textures.factor() as u8;
        for (i, (id, t)) in missing_ids.into_iter().zip(made).enumerate() {
            let (key, patch) = &missing[i];
            let had = self.slots.get(&id).copied();
            let job = |ticket| Job {
                ticket,
                frame: frames,
                priority: u8::from(!missing_obj[i]),
                factor,
                key: *key,
                patch: patch.clone(),
            };
            if let (true, Some(t)) = (keep, &t) {
                self.fresh
                    .insert(id, (self.frames, job(0).cache_key(), t.clone()));
            }
            if let (Some(t), true) = (&t, smooth) {
                if let Some((shape, colours)) = patch.as_deref().and_then(|p| shape_of(key, p)) {
                    self.note_shape(shape, colours, t.clone());
                }
            }
            if t.is_none() && background && !waiting[i] {
                let ticket = self.next_ticket;
                self.next_ticket = self.next_ticket.wrapping_add(1);
                self.jobs.push(job(ticket));
                let shape = patch.as_deref().and_then(|p| shape_of(key, p));
                let cache_key = keep.then(|| job(0).cache_key());
                self.pending.insert(
                    ticket,
                    Pending {
                        id,
                        frame: self.frames,
                        shape,
                        cache_key,
                    },
                );
                self.pending_ids.insert(id, ticket);
            }
            match (t, had) {
                // Smoothed: into its slot (taking the plain one's place).
                (Some(t), Some(s)) => {
                    self.plain_for_now.remove(&id);
                    uploads.push((s, t));
                }
                (Some(t), None) => uploads.push((self.take_slot(id), t)),
                // Not smoothed this frame: plain until it is.
                (None, Some(_)) => {}
                // Not smoothed this frame: a recoloured stand-in (a fade's step before), else
                // plain, until it is.
                (None, None) => {
                    let stand_in = if smooth {
                        patch.as_deref().and_then(|p| self.stand_in(key, p))
                    } else {
                        None
                    };
                    let s = self.take_slot(id);
                    self.plain_for_now.insert(id);
                    uploads.push((s, stand_in.unwrap_or_else(|| textures.plain(key))));
                }
            }
        }
        for (id, t) in missing_text {
            uploads.push((self.take_slot(id), t));
        }
        let quads = wanted
            .iter()
            .filter_map(|(q, id, _)| Some((*q, *self.slots.get(id)?)))
            .collect();
        Prepared { uploads, quads }
    }
}

impl Atlas {
    /// The corners of each quad drawn into `dst` (x, y, width, height) for a frame `fw` × `fh`
    /// pixels: four (x, y, u, v) a quad, top left, top right, bottom right, bottom left, with u and
    /// v in 0..1 of the atlas.
    pub fn corners(
        &self,
        quads: &[(Quad, u32)],
        dst: (f32, f32, f32, f32),
        fw: usize,
        fh: usize,
    ) -> Vec<[f32; 4]> {
        self.corners_moved(quads, dst, fw, fh, None)
    }

    /// As [`Atlas::corners`], each object's quads moved by its offset in the frame's pixels
    /// (`moved`, by OAM index: an object between two places).
    pub fn corners_moved(
        &self,
        quads: &[(Quad, u32)],
        dst: (f32, f32, f32, f32),
        fw: usize,
        fh: usize,
        moved: Option<&[(f32, f32); 40]>,
    ) -> Vec<[f32; 4]> {
        let sx = dst.2 / fw as f32;
        let sy = dst.3 / fh as f32;
        let size = self.size as f32;
        let texel = self.slot as f32 / 8.0 / size;
        let mut out = Vec::with_capacity(quads.len() * 4);
        for &(q, s) in quads {
            let (ox, oy) = self.slot_origin(s);
            let (ox, oy) = (ox as f32 / size, oy as f32 / size);
            let (mx, my) = match (moved, q.slot) {
                (Some(m), s) if s > 0 => m[usize::from(s - 1)],
                _ => (0.0, 0.0),
            };
            let x0 = dst.0 + (f32::from(q.x) + mx) * sx;
            let y0 = dst.1 + (f32::from(q.y) + my) * sy;
            // From the far edge's own place, not x0 + w: neighbours then share their edge to the bit,
            // and no row or column of pixels falls between them.
            let x1 = dst.0 + (f32::from(q.x + q.w) + mx) * sx;
            let y1 = dst.1 + (f32::from(q.y + q.h) + my) * sy;
            // Half an atlas texel inside the quad's texels: sampling at its edges never reaches
            // the next slot's texture (a 1-pixel line of another tile, as rounding would).
            let inset = |a: f32, b: f32| {
                let e = 0.5 / size * (b - a).signum();
                (a + e, b - e)
            };
            let (u0, u1) = inset(ox + q.u0 * texel, ox + q.u1 * texel);
            let (v0, v1) = inset(oy + q.v0 * texel, oy + q.v1 * texel);
            out.extend([
                [x0, y0, u0, v0],
                [x1, y0, u1, v0],
                [x1, y1, u1, v1],
                [x0, y1, u0, v1],
            ]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_quad_moves_by_its_offset_and_nothing_else_does() {
        let quad = |slot| Quad {
            x: 10,
            y: 20,
            w: 8,
            h: 8,
            tile: 0,
            slot,
            u0: 0.0,
            u1: 8.0,
            v0: 0.0,
            v1: 8.0,
        };
        let mut moved = [(0.0, 0.0); 40];
        moved[3] = (0.5, -0.25);
        let a = Atlas::default();
        let dst = (0.0, 0.0, 640.0, 576.0);
        let c = a.corners_moved(&[(quad(0), 0), (quad(4), 0)], dst, 160, 144, Some(&moved));
        assert_eq!((c[0][0], c[0][1]), (40.0, 80.0), "the background stays");
        assert_eq!(
            (c[4][0], c[4][1]),
            (42.0, 79.0),
            "object 3 half a pixel right, a quarter up"
        );
    }

    #[test]
    fn tiles_beyond_the_smoothing_time_are_drawn_plain_not_left_out() {
        // 40 tiles never seen, more than a frame smooths: every quad drawn the first frame (the
        // rest plain), all smoothed in the frames after.
        let mut frame = TileFrame::new(8 * 40, 8);
        frame.clear();
        for t in 0..40u8 {
            let id = frame.id(TileKey {
                data: [t; 16],
                colors: [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, u32::from(t)],
                transparent: false,
            });
            for y in 0..8 {
                for x in 0..8 {
                    frame.bg[y * frame.width + usize::from(t) * 8 + x] =
                        rc_hw::tiles::pack(id, x as u8, y as u8);
                }
            }
        }
        let mut textures = Textures::new(tiles::Mode::Smooth, None, None);
        let mut atlas = Atlas::default();
        let first = atlas.prepare(&frame, &mut textures);
        assert_eq!(first.quads.len(), 40, "every tile drawn");
        assert_eq!(first.uploads.len(), 40, "every tile in the atlas");
        assert!(!atlas.plain_for_now.is_empty(), "some plain for now");
        for _ in 0..20 {
            let p = atlas.prepare(&frame, &mut textures);
            assert_eq!(p.quads.len(), 40);
        }
        assert!(atlas.plain_for_now.is_empty(), "all smoothed since");
    }

    /// A frame of 40 tiles never seen, side by side, in colours `tint` apart.
    fn forty(tint: u32) -> TileFrame {
        let mut frame = TileFrame::new(8 * 40, 8);
        frame.clear();
        for t in 0..40u8 {
            let id = frame.id(TileKey {
                data: [
                    t,
                    !t,
                    t ^ 0x5a,
                    t,
                    0xf0,
                    0x0f,
                    t,
                    0x81,
                    t,
                    0,
                    t,
                    0xff,
                    t,
                    0x3c,
                    t,
                    0x42,
                ],
                colors: [
                    0x00a0_2020 + tint,
                    0x0020_a020 + tint,
                    0x0020_20a0 + tint,
                    0x0040_4040 + tint,
                ],
                transparent: false,
            });
            for y in 0..8 {
                for x in 0..8 {
                    frame.bg[y * frame.width + usize::from(t) * 8 + x] =
                        rc_hw::tiles::pack(id, x as u8, y as u8);
                }
            }
        }
        frame
    }

    #[test]
    fn textures_beyond_the_time_go_out_as_jobs_and_come_back() {
        let frame = forty(0);
        let mut textures = Textures::new(tiles::Mode::Smooth, None, None);
        let mut atlas = Atlas::default();
        atlas.in_background();
        let first = atlas.prepare(&frame, &mut textures);
        assert_eq!(first.quads.len(), 40, "every tile drawn");
        let (jobs, stores) = atlas.take_jobs();
        assert!(!jobs.is_empty(), "the rest out as jobs");
        assert!(stores.is_empty(), "nothing kept after one frame");
        // Asked for once: the next frame waits for them. Those made here, shown again, are kept.
        atlas.prepare(&frame, &mut textures);
        let (again, stores) = atlas.take_jobs();
        assert!(again.is_empty(), "not asked for twice");
        assert_eq!(jobs.len() + stores.len(), 40, "each smoothed here or out");
        for j in &jobs {
            atlas.deliver(j.ticket, Some(j.run()));
        }
        let p = atlas.prepare(&frame, &mut textures);
        assert_eq!(p.uploads.len(), jobs.len(), "the smoothed ones uploaded");
        assert!(atlas.plain_for_now.is_empty(), "none plain any more");
        // A ticket unknown, or a dropped job, changes nothing.
        atlas.deliver(9999, Some(jobs[0].run()));
        assert!(atlas.prepare(&frame, &mut textures).uploads.is_empty());
    }

    #[test]
    fn a_fade_step_is_drawn_with_the_step_before_recoloured_until_smoothed() {
        let mut textures = Textures::new(tiles::Mode::Smooth, None, None);
        let mut atlas = Atlas::default();
        atlas.without_time_limit();
        let before = atlas.prepare(&forty(0), &mut textures);
        atlas.no_time_limit = false;
        // A slow machine: the least a frame smooths.
        atlas.smooth_cost = 1.0;
        // The next step: every colour 16 lighter. What this frame cannot smooth stands in, in
        // the step's own colours (not the step before's: tiles of another shade, a pattern of
        // squares across a fade).
        let tint = 0x0010_1010;
        let step = atlas.prepare(&forty(tint), &mut textures);
        assert_eq!(step.quads.len(), 40, "every tile drawn");
        let mean = |t: &Texture| {
            let n = t.pixels.len() as f32;
            [0, 1, 2].map(|c| t.pixels.iter().map(|p| f32::from(p[c])).sum::<f32>() / n)
        };
        let mut exact = Textures::new(tiles::Mode::Smooth, None, None);
        exact.set_factor(textures.factor());
        let mut stood_in = 0;
        for (s, t) in &step.uploads {
            // The tile this slot draws, smoothed exactly in the step's colours.
            let q = step.quads.iter().find(|q| q.1 == *s).expect("drawn");
            let key = forty(tint).tiles[usize::from(q.0.tile)];
            let want = exact.make(&key);
            let old = before.uploads.iter().find(|u| {
                before
                    .quads
                    .iter()
                    .any(|b| b.1 == u.0 && b.0.tile == q.0.tile)
            });
            let (m, w) = (mean(t), mean(&want));
            if t.pixels != textures.plain(&key).pixels {
                stood_in += 1;
                for c in 0..3 {
                    assert!((m[c] - w[c]).abs() < 3.0, "the step's colours: {m:?} {w:?}");
                }
                if let Some((_, o)) = old {
                    let o = mean(o);
                    assert!(
                        (o[0] - m[0]).abs() > 8.0,
                        "not the step before's: {o:?} {m:?}"
                    );
                }
            }
        }
        assert!(stood_in > 0, "the step before stands in, recoloured");
        // Colours far off: plain.
        let far_frame = forty(0x0060_6060);
        let far = atlas.prepare(&far_frame, &mut textures);
        let plain = far.uploads.iter().filter(|(s, t)| {
            far.quads.iter().any(|q| {
                let key = &far_frame.tiles[usize::from(q.0.tile)];
                q.1 == *s && t.pixels == textures.plain(key).pixels
            })
        });
        assert!(plain.count() > 0, "plain beyond the colours close by");
    }

    #[test]
    fn objects_are_smoothed_before_the_background() {
        // 40 background tiles never seen and one object's: the object's smoothed in the first
        // frame, however many background tiles wait.
        let mut frame = TileFrame::new(8 * 40, 16);
        frame.clear();
        let key = |t: u8| TileKey {
            data: [t; 16],
            colors: [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, u32::from(t)],
            transparent: false,
        };
        for t in 0..40u8 {
            let id = frame.id(key(t));
            for y in 0..8 {
                for x in 0..8 {
                    frame.bg[y * frame.width + usize::from(t) * 8 + x] =
                        rc_hw::tiles::pack(id, x as u8, y as u8);
                }
            }
        }
        let object = frame.id(TileKey {
            transparent: true,
            ..key(200)
        });
        for y in 0..8 {
            for x in 0..8 {
                frame.obj[(8 + y) * frame.width + 100 + x] =
                    rc_hw::tiles::pack(object, x as u8, y as u8);
            }
        }
        let mut textures = Textures::new(tiles::Mode::Smooth, None, None);
        let mut atlas = Atlas::default();
        atlas.prepare(&frame, &mut textures);
        assert!(
            !atlas.plain_for_now.is_empty(),
            "background tiles plain for now"
        );
        assert!(
            atlas
                .plain_for_now
                .iter()
                .all(|id| id.0 != frame.tiles[usize::from(object)]),
            "the object smoothed"
        );
    }

    #[test]
    fn neighbouring_quads_share_their_edges_to_the_bit() {
        // A picture drawn at an uneven size (a full screen at 125 %, say): the bottom of one row
        // of runs is the top of the next, exactly, else a line of pixels falls between them.
        let quad = |x, y| Quad {
            x,
            y,
            w: 1,
            h: 1,
            tile: 0,
            slot: 0,
            u0: 0.0,
            u1: 8.0,
            v0: 0.0,
            v1: 8.0,
        };
        let mut quads = Vec::new();
        for y in 0..144 {
            for x in 0..160 {
                quads.push((quad(x, y), 0));
            }
        }
        let c = Atlas::default().corners(&quads, (0.3, 17.7, 1199.9, 1079.6), 160, 144);
        for (i, q) in c.chunks(4).enumerate() {
            let (x, y) = (i % 160, i / 160);
            if x + 1 < 160 {
                assert_eq!(q[1][0].to_bits(), c[(i + 1) * 4][0].to_bits(), "column {x}");
            }
            if y + 1 < 144 {
                assert_eq!(q[2][1].to_bits(), c[(i + 160) * 4][1].to_bits(), "row {y}");
            }
        }
    }
}
