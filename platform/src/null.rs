// SPDX-License-Identifier: MIT
//! No window: frames are counted and kept, input comes from a script, nothing is paced. For
//! tests, CI and benchmarks.
//!
//! - `RC_SCREENSHOT=file.png@N[,file.png@M...]`: the picture of frame N as PNG.
//! - `RC_VIEW=WxH`: a view of W × H pixels around the picture, as `view` and `zoom` make it in
//!   the window (docs/PLAN.md M6c); screenshots show it. `RC_VIEW=WxH@N`: from frame N on, the
//!   screen's own size before, or `RC_VIEW_BEFORE=WxH` (a phone turned from portrait).
//! - `RC_INPUT=N:buttons:frames,...`: from frame N hold `buttons` (any of `udlrabst`: up, down,
//!   left, right, A, B, Select, Start) for `frames` frames; `RC_INPUT=@file` reads the list from a
//!   file (as `RC_RECORD` writes it).
//! - `RC_TELEPORT=L[n]@N`: at frame N go into level L (1–25; `n`: at night), as the window's
//!   developer menu does; `RC_TELEPORT=golf@N` to the mini-golf.
//! - `RC_WAV=file.wav`: the sound as heard (with the instruments when they play), written at the
//!   end. Never committed or shared: it is the game's music.
//! - `RC_MUSIC=instruments|original`: the setting `music` (docs/PLAN.md M6d) for this run; the
//!   SoundFont from `RC_SOUNDFONT=file.sf2`, else as the window finds it (`music/` in the user
//!   directory).
//! - `RC_MUSIC_MIDI=file.mid`: the notes read from the sound unit as a MIDI file, as the
//!   instruments would get them (no SoundFont needed; the channels it reads are left out of
//!   `RC_WAV` unless a SoundFont plays them). `RC_MUSIC_LOG=1`: each note on stderr.
//! - `RC_RUMBLE_LOG=1`: each rumble the game module asks for on stderr, with its frame.
//! - `RC_REWIND=N:frames,...`: rewind on (the setting `rewind`), held from frame N for `frames`
//!   frames.

use crate::music::{Instruments, Message, Translator};
use crate::{button, Host, Input, Options, Picture, SCREEN_H, SCREEN_W};

pub struct Null {
    /// Frames shown so far.
    pub frames: u64,
    /// Stop after this many frames (`RC_FRAMES`); 0: never.
    pub limit: u64,
    /// The last picture, for screenshots.
    pub last: Box<Picture>,
    shots: Vec<(u64, String)>,
    presses: Vec<(u64, u8, u64)>,
    /// `RC_VIEW=WxH[@N]`: a wider view (screenshots then show it), from frame N.
    view: Option<(usize, usize)>,
    view_from: u64,
    view_before: (usize, usize),
    /// `RC_VIEWHASH=file`: each frame's wider view hashed (its pixels, where the screen lies in
    /// it, its tile layer), a line each (to hold the view's drawing to an earlier build's).
    view_hashes: Option<std::io::BufWriter<std::fs::File>>,
    /// `RC_TELEPORT`: into a level at a frame.
    teleport: Option<(u64, crate::Teleport)>,
    /// `RC_MUSIC`, `RC_MUSIC_MIDI`, `RC_MUSIC_LOG`, `RC_WAV`.
    music: Option<Box<Music>>,
    /// The setting `rewind` (or `RC_REWIND`), and `RC_REWIND`'s holds: (from frame, frames).
    rewind: bool,
    rewinds: Vec<(u64, u64)>,
}

/// The headless run's music: the instruments, the notes as MIDI, the sound as heard.
struct Music {
    translator: Translator,
    instruments: Option<Instruments>,
    midi: Option<(String, Vec<(u64, Message)>)>,
    log: bool,
    wav: Option<(String, Vec<i16>)>,
    /// Samples (stereo frames) so far: where the next ones start.
    samples: u64,
}

impl Music {
    fn from_env(options: &Options) -> Option<Music> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let wav = var("RC_WAV");
        let midi = var("RC_MUSIC_MIDI");
        let log = var("RC_MUSIC_LOG").is_some();
        let instruments =
            var("RC_MUSIC").map_or(options.settings.instruments(), |m| m == "instruments");
        if wav.is_none() && midi.is_none() && !log && !instruments {
            return None;
        }
        let user = options.settings_dir.clone().unwrap_or_else(crate::user_dir);
        let pack = options.pack_dir.as_deref();
        let map = crate::music::load_map(Some(&user), pack, options.music_map);
        let synth = if instruments {
            let path = var("RC_SOUNDFONT")
                .map(std::path::PathBuf::from)
                .or_else(|| crate::music::find_soundfont(&user, pack));
            match path {
                Some(p) => Instruments::load(&p, map.clone())
                    .map_err(|e| eprintln!("RC_MUSIC: {e}"))
                    .ok(),
                None if !options.soundfont.is_empty() => {
                    Instruments::new(options.soundfont, map.clone())
                        .map_err(|e| eprintln!("RC_MUSIC: the built-in SoundFont: {e}"))
                        .ok()
                }
                None => {
                    eprintln!("RC_MUSIC: no SoundFont (RC_SOUNDFONT): the original plays");
                    None
                }
            }
        } else {
            None
        };
        let translator = Translator::new(map);
        let midi = midi.map(|f| {
            let setup = translator.setup().into_iter().map(|m| (0, m)).collect();
            (f, setup)
        });
        Some(Music {
            translator,
            instruments: synth,
            midi,
            log,
            wav: wav.map(|f| (f, Vec::new())),
            samples: 0,
        })
    }

    /// Whether notes are read at all.
    fn channels(&self) -> u8 {
        if self.instruments.is_some() || self.midi.is_some() || self.log {
            self.translator.map.channels
        } else {
            0
        }
    }

    fn notes(&mut self, events: &[(usize, rc_hw::music::Event)]) {
        for &(at, e) in events {
            let sample = self.samples + at as u64;
            if self.log {
                let wave = match e {
                    rc_hw::music::Event::On {
                        timbre: rc_hw::music::Timbre::Wave { id, .. },
                        ..
                    } => format!(" (wave {id:08x})"),
                    _ => String::new(),
                };
                let s = sample as f64 / f64::from(crate::AUDIO_RATE);
                eprintln!("music {s:9.3} s {e:?}{wave}");
            }
            let messages = self.translator.translate(e);
            if let Some((_, v)) = &mut self.midi {
                v.extend(messages.into_iter().map(|m| (sample, m)));
            }
        }
        if let Some(i) = &mut self.instruments {
            i.notes(events);
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        let mut v = samples.to_vec();
        if let Some(i) = &mut self.instruments {
            i.mix(&mut v);
        }
        if let Some((_, w)) = &mut self.wav {
            w.extend_from_slice(&v);
        }
        self.samples += (samples.len() / 2) as u64;
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        if let Some((f, m)) = &self.midi {
            if let Err(e) = std::fs::write(f, crate::music::midi_file(m)) {
                eprintln!("RC_MUSIC_MIDI: {f}: {e}");
            }
        }
        if let Some((f, w)) = &self.wav {
            if let Err(e) = std::fs::write(f, crate::music::wav_file(w)) {
                eprintln!("RC_WAV: {f}: {e}");
            }
        }
    }
}

impl Null {
    /// The null backend as `open` makes it: [`Null::default`] with the music `options` and the
    /// environment ask for.
    pub fn new(options: &Options) -> Null {
        let d = Null::default();
        Null {
            music: Music::from_env(options).map(Box::new),
            rewind: d.rewind || options.settings.rewind,
            ..d
        }
    }
}

/// `L[n]@N`: level L (night with `n`) at frame N.
pub(crate) fn parse_teleport(v: &str) -> Option<(u64, crate::Teleport)> {
    let (what, at) = v.split_once('@')?;
    if let Some(n) = what.strip_prefix("boss") {
        let n: u8 = n
            .parse()
            .ok()
            .filter(|&n| (1..=crate::BOSSES.len() as u8).contains(&n))?;
        let t = crate::Teleport {
            level: crate::TELEPORT_BOSS + n - 1,
            night: false,
        };
        return Some((at.parse().ok()?, t));
    }
    if what == "final" {
        let t = crate::Teleport {
            level: crate::TELEPORT_FINAL,
            night: false,
        };
        return Some((at.parse().ok()?, t));
    }
    if what == "golf" {
        let t = crate::Teleport {
            level: crate::TELEPORT_GOLF,
            night: false,
        };
        return Some((at.parse().ok()?, t));
    }
    let night = what.ends_with('n');
    let level = what.trim_end_matches('n').parse().ok()?;
    Some((at.parse().ok()?, crate::Teleport { level, night }))
}

/// The wider view's hash: its size, the screen's place in it and the world's, its pixels and
/// (when the PPU records them) its tiles.
fn view_hash(w: &rc_hw::wide::Wide) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (w.width, w.height, w.inner_x, w.inner_y, w.origin).hash(&mut h);
    w.pixels.hash(&mut h);
    if let Some(t) = &w.tiles {
        (&t.bg, &t.obj, &t.tiles, t.valid).hash(&mut h);
    }
    h.finish()
}

fn parse_shots(s: &str) -> Vec<(u64, String)> {
    s.split(',')
        .filter_map(|e| {
            let (path, n) = e.rsplit_once('@')?;
            Some((n.parse().ok()?, path.to_string()))
        })
        .collect()
}

/// `RC_INPUT`'s presses (the window's too).
pub(crate) fn scripted_input() -> Vec<(u64, u8, u64)> {
    std::env::var("RC_INPUT")
        .map(|s| match s.strip_prefix('@') {
            Some(f) => std::fs::read_to_string(f).unwrap_or_default(),
            None => s,
        })
        .map(|s| parse_input(s.trim()))
        .unwrap_or_default()
}

/// The buttons the presses hold at frame `n`.
pub(crate) fn scripted_buttons(presses: &[(u64, u8, u64)], n: u64) -> u8 {
    presses
        .iter()
        .filter(|&&(at, _, len)| n >= at && n < at + len)
        .fold(0, |b, &(_, x, _)| b | x)
}

fn parse_input(s: &str) -> Vec<(u64, u8, u64)> {
    s.split(',')
        .filter_map(|e| {
            let mut it = e.split(':');
            let at = it.next()?.parse().ok()?;
            let mut b = 0;
            for ch in it.next()?.chars() {
                b |= match ch {
                    'u' => button::UP,
                    'd' => button::DOWN,
                    'l' => button::LEFT,
                    'r' => button::RIGHT,
                    'a' => button::A,
                    'b' => button::B,
                    's' => button::SELECT,
                    't' => button::START,
                    _ => 0,
                };
            }
            let len = it.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            Some((at, b, len))
        })
        .collect()
}

impl Default for Null {
    fn default() -> Null {
        Null {
            frames: 0,
            limit: 0,
            last: Box::new([0; SCREEN_W * SCREEN_H]),
            view: std::env::var("RC_VIEW").ok().and_then(|v| {
                let v = v.split('@').next().unwrap_or("");
                let (w, h) = v.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            }),
            view_from: std::env::var("RC_VIEW")
                .ok()
                .and_then(|v| v.split_once('@')?.1.parse().ok())
                .unwrap_or(0),
            view_before: std::env::var("RC_VIEW_BEFORE")
                .ok()
                .and_then(|v| {
                    let (w, h) = v.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                })
                .unwrap_or((SCREEN_W, SCREEN_H)),
            shots: std::env::var("RC_SCREENSHOT")
                .map(|s| parse_shots(&s))
                .unwrap_or_default(),
            presses: scripted_input(),
            teleport: std::env::var("RC_TELEPORT")
                .ok()
                .and_then(|v| parse_teleport(&v)),
            view_hashes: std::env::var("RC_VIEWHASH").ok().and_then(|p| {
                std::fs::File::create(&p)
                    .map_err(|e| eprintln!("RC_VIEWHASH: {p}: {e}"))
                    .ok()
                    .map(std::io::BufWriter::new)
            }),
            music: None,
            rewind: std::env::var_os("RC_REWIND").is_some(),
            rewinds: std::env::var("RC_REWIND")
                .map(|v| {
                    v.split(',')
                        .filter_map(|e| {
                            let (at, n) = e.split_once(':')?;
                            Some((at.trim().parse().ok()?, n.trim().parse().ok()?))
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

impl Host for Null {
    fn rumble(&mut self, r: crate::Rumble) {
        if std::env::var_os("RC_RUMBLE_LOG").is_some() {
            eprintln!(
                "rumble {} low {:.2} high {:.2} {} ms",
                self.frames, r.low, r.high, r.ms
            );
        }
    }

    fn frame(
        &mut self,
        picture: &Picture,
        _tiles: Option<&rc_hw::tiles::TileFrame>,
        wide: Option<&rc_hw::wide::Wide>,
    ) -> Input {
        self.frames += 1;
        self.last.copy_from_slice(picture);
        let n = self.frames;
        if let Some(out) = &mut self.view_hashes {
            use std::io::Write;
            let line = wide.map_or(0, view_hash);
            let _ = writeln!(out, "{line:016x}");
        }
        for (_, path) in self.shots.iter().filter(|(at, _)| *at == n) {
            let png = match wide {
                Some(w) => crate::png::encode_rgba(
                    w.width,
                    w.height,
                    &w.pixels
                        .iter()
                        .map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                        .collect::<Vec<_>>(),
                ),
                None => crate::png::encode(picture),
            };
            if let Err(e) = std::fs::write(path, png) {
                eprintln!("RC_SCREENSHOT: {path}: {e}");
            }
        }
        let buttons = scripted_buttons(&self.presses, n);
        Input {
            buttons,
            quit: self.limit != 0 && self.frames >= self.limit,
            // The sound is made only for the music's files.
            fast_forward: self.music.is_none(),
            rewind: self
                .rewinds
                .iter()
                .any(|&(at, len)| n >= at && n < at + len),
            teleport: self.teleport.filter(|(at, _)| *at == n).map(|(_, t)| t),
            edit: None,
        }
    }
    fn audio(&mut self, samples: &[i16]) {
        if let Some(m) = &mut self.music {
            m.audio(samples);
        }
    }

    fn music_channels(&self) -> u8 {
        self.music.as_ref().map_or(0, |m| m.channels())
    }

    fn music_chords(&self) -> bool {
        self.music.as_ref().is_none_or(|m| m.translator.map.chords)
    }

    fn music(&mut self, events: &[(usize, rc_hw::music::Event)]) {
        if let Some(m) = &mut self.music {
            m.notes(events);
        }
    }

    fn rewind(&self) -> bool {
        self.rewind
    }

    fn view(&self) -> Option<(usize, usize)> {
        match self.view {
            Some(_) if self.frames < self.view_from => Some(self.view_before),
            v => v,
        }
    }
}
