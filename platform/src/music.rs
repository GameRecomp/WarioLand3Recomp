// SPDX-License-Identifier: MIT
//! The music played again by a SoundFont's instruments (`music = instruments`, docs/PLAN.md
//! M6d, layers 4 and 5): the notes the APU's decoder reads ([`rc_hw::music`]) become MIDI
//! messages by an instrument map ([`Map`]), a SoundFont 2 synthesizer (`rustysynth`) plays them,
//! and its sound joins the chip's, whose converted channels the APU leaves out of the mix.
//!
//! The SoundFont is the player's: the first `.sf2` file in `music/` of the user directory (or of
//! the pack chosen). Without one the setting does nothing (the window's menu says so). The map is
//! the game's (`assets/music/<game>.toml`, built in); `music/instruments.toml` beside the
//! SoundFont takes its place, to tune by ear.

use rc_hw::music::{Event, NoiseKind, Timbre, WaveShape, BEND_RANGE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The folder in the user directory (and in a pack) with the SoundFont and the map.
pub const DIR: &str = "music";
/// The map that takes the game's place, in [`DIR`].
pub const MAP_FILE: &str = "instruments.toml";

/// A General MIDI instrument for a sound of the chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Patch {
    /// 0..=127 (the map numbers them 1..=128, as the General MIDI list does).
    pub program: u8,
    pub bank: u8,
    /// Octaves up (or down) from the chip's key.
    pub octave: i8,
    /// The channel's volume (MIDI controller 7), 0..=127.
    pub volume: u8,
}

impl Patch {
    const fn new(program_1: u8, volume: u8) -> Patch {
        Patch {
            program: program_1 - 1,
            bank: 0,
            octave: 0,
            volume,
        }
    }
}

/// Which instrument plays what: by the timbre the decoder gives each note.
#[derive(Debug, Clone, PartialEq)]
pub struct Map {
    /// The channels instruments play (bit 0: channel 1).
    pub channels: u8,
    /// Arpeggios as chords.
    pub chords: bool,
    /// The instruments' loudness against the chip's.
    pub gain: f32,
    /// By duty: 12.5, 25, 50, 75 %.
    pub square: [Patch; 4],
    /// The wave channel below this key: [`Map::bass`].
    pub bass_below: f32,
    pub bass: Patch,
    pub soft: Patch,
    pub hollow: Patch,
    pub bright: Patch,
    /// By the wave's id ([`rc_hw::music::wave_id`]).
    pub waves: HashMap<u32, Patch>,
    /// General MIDI drum keys for the noise: kick, snare, hat, cymbal.
    pub drums: [u8; 4],
}

impl Default for Map {
    /// A map by timbre alone: a reed for the thinnest pulse, a square lead, a flute at half; the
    /// wave channel a bass low, strings, an organ or synth strings above.
    fn default() -> Map {
        Map {
            channels: 0b0111,
            chords: true,
            gain: 1.0,
            square: [
                Patch::new(72, 100),
                Patch::new(81, 90),
                Patch::new(74, 110),
                Patch::new(81, 90),
            ],
            bass_below: 55.0,
            bass: Patch::new(34, 110),
            soft: Patch::new(49, 100),
            hollow: Patch::new(20, 90),
            bright: Patch::new(51, 90),
            waves: HashMap::new(),
            drums: [36, 38, 42, 49],
        }
    }
}

impl Map {
    /// The presets the map plays ([`crate::sf2::subset`]): each instrument's bank and program,
    /// and the drum kit (bank 128, program 0) with the drums' keys.
    pub fn presets(&self) -> Vec<crate::sf2::Want> {
        let mut out: Vec<crate::sf2::Want> = Vec::new();
        let patches =
            self.square
                .iter()
                .chain([&self.bass, &self.soft, &self.hollow, &self.bright]);
        for p in patches.chain(self.waves.values()) {
            let w = crate::sf2::Want {
                bank: u16::from(p.bank),
                program: u16::from(p.program),
                keys: None,
            };
            if !out.contains(&w) {
                out.push(w);
            }
        }
        out.push(crate::sf2::Want {
            bank: 128,
            program: 0,
            keys: Some(self.drums.to_vec()),
        });
        out
    }

    /// The map in `text` (TOML, `assets/music/warioland3.toml` explains it) over the defaults.
    pub fn parse(text: &str) -> Result<Map, String> {
        let t: toml::Table = text.parse().map_err(|e: toml::de::Error| e.to_string())?;
        let mut m = Map::default();
        let int = |v: &toml::Value, what: &str, range: std::ops::RangeInclusive<i64>| {
            v.as_integer()
                .filter(|x| range.contains(x))
                .ok_or(format!("{what}: a number in {range:?}"))
        };
        let patch = |v: &toml::Value, what: &str, base: Patch| -> Result<Patch, String> {
            let t = v.as_table().ok_or(format!("{what}: {{ program = ... }}"))?;
            let mut p = base;
            for (k, v) in t {
                let w = format!("{what}.{k}");
                match k.as_str() {
                    "program" => p.program = int(v, &w, 1..=128)? as u8 - 1,
                    "bank" => p.bank = int(v, &w, 0..=128)? as u8,
                    "octave" => p.octave = int(v, &w, -4..=4)? as i8,
                    "volume" => p.volume = int(v, &w, 0..=127)? as u8,
                    _ => return Err(format!("{w}: not known")),
                }
            }
            Ok(p)
        };
        for (k, v) in &t {
            match k.as_str() {
                "channels" => {
                    let list = v.as_array().ok_or("channels: a list like [1, 2, 3]")?;
                    m.channels = 0;
                    for c in list {
                        m.channels |= 1 << (int(c, "channels", 1..=4)? - 1);
                    }
                }
                "chords" => m.chords = v.as_bool().ok_or("chords: true or false")?,
                "gain" => {
                    m.gain = v
                        .as_float()
                        .or(v.as_integer().map(|x| x as f64))
                        .filter(|x| (0.0..=8.0).contains(x))
                        .ok_or("gain: a number 0 to 8")? as f32
                }
                "square" | "wave" | "waves" | "noise" => {
                    let table = v.as_table().ok_or(format!("{k}: a table"))?;
                    for (name, v) in table {
                        let what = format!("{k}.{name}");
                        match (k.as_str(), name.as_str()) {
                            ("square", d) if d.starts_with("duty") => {
                                let i = ["duty12", "duty25", "duty50", "duty75"]
                                    .iter()
                                    .position(|x| x == &d)
                                    .ok_or(format!("{what}: not known"))?;
                                m.square[i] = patch(v, &what, m.square[i])?;
                            }
                            ("wave", "bass_below") => m.bass_below = int(v, &what, 0..=127)? as f32,
                            ("wave", "bass") => m.bass = patch(v, &what, m.bass)?,
                            ("wave", "soft") => m.soft = patch(v, &what, m.soft)?,
                            ("wave", "hollow") => m.hollow = patch(v, &what, m.hollow)?,
                            ("wave", "bright") => m.bright = patch(v, &what, m.bright)?,
                            ("waves", id) => {
                                let id = u32::from_str_radix(id, 16)
                                    .map_err(|_| format!("{what}: an id in hex"))?;
                                m.waves.insert(id, patch(v, &what, Patch::new(1, 100))?);
                            }
                            ("noise", n) => {
                                let i = ["kick", "snare", "hat", "cymbal"]
                                    .iter()
                                    .position(|x| x == &n)
                                    .ok_or(format!("{what}: not known"))?;
                                m.drums[i] = int(v, &what, 0..=127)? as u8;
                            }
                            _ => return Err(format!("{what}: not known")),
                        }
                    }
                }
                _ => return Err(format!("{k}: not known")),
            }
        }
        Ok(m)
    }

    /// The patch for a note of `timbre` at `key`.
    pub fn patch(&self, timbre: Timbre, key: f32) -> Patch {
        match timbre {
            Timbre::Square(d) => self.square[usize::from(d & 3)],
            Timbre::Wave { id, .. } if self.waves.contains_key(&id) => self.waves[&id],
            Timbre::Wave { .. } if key < self.bass_below => self.bass,
            Timbre::Wave { shape, .. } => match shape {
                WaveShape::Soft => self.soft,
                WaveShape::Hollow => self.hollow,
                WaveShape::Bright => self.bright,
            },
            // The drums' channel: no program of its own.
            Timbre::Noise(_) => Patch::new(1, 110),
        }
    }

    fn drum(&self, kind: NoiseKind) -> u8 {
        self.drums[match kind {
            NoiseKind::Kick => 0,
            NoiseKind::Snare => 1,
            NoiseKind::Hat => 2,
            NoiseKind::Cymbal => 3,
        }]
    }
}

/// The synthesizer's output scaled so that a map's `gain = 1.0` makes a note about as loud as the
/// chip's (measured over the title music with a General MIDI SoundFont: the instruments came out
/// some 15 dB below the channels they replace).
const LEVEL: f32 = 5.0;

/// A MIDI message: status (with the channel), two data bytes.
pub type Message = [u8; 3];

/// The MIDI channel of a sound channel: 1–3 as they are, the noise on the drums' (10).
fn midi_channel(ch: u8) -> u8 {
    if ch == 3 {
        9
    } else {
        ch
    }
}

#[derive(Debug, Clone, Default)]
struct Voice {
    /// The keys sounding (MIDI), the first one's key with its fraction (the bend is from it).
    keys: Vec<u8>,
    first: f32,
    patch: Option<Patch>,
    pan: Option<(bool, bool)>,
}

/// Notes to MIDI messages by a [`Map`] (shared by the synthesizer and `RC_MUSIC_MIDI`).
#[derive(Debug, Clone)]
pub struct Translator {
    pub map: Map,
    voices: [Voice; 4],
    /// NR50: each side's volume.
    pub master: [f32; 2],
}

impl Translator {
    pub fn new(map: Map) -> Translator {
        Translator {
            map,
            voices: Default::default(),
            master: [1.0; 2],
        }
    }

    /// The messages that set the channels up: the pitch bend's range for the melodic ones.
    pub fn setup(&self) -> Vec<Message> {
        let mut m = Vec::new();
        for c in 0..3u8 {
            let s = 0xb0 | c;
            m.extend([
                [s, 101, 0],
                [s, 100, 0],
                [s, 6, BEND_RANGE as u8],
                [s, 38, 0],
                [s, 101, 127],
                [s, 100, 127],
            ]);
        }
        m
    }

    fn expression(volume: u8) -> u8 {
        // Voices take (volume × expression)² as their gain; the chip's volume is linear.
        (127.0 * (f32::from(volume.min(15)) / 15.0).sqrt()).round() as u8
    }

    fn bend(semitones: f32) -> Message {
        let v = (8192.0 + semitones / BEND_RANGE * 8192.0)
            .round()
            .clamp(0.0, 16383.0) as u16;
        [0, (v & 127) as u8, (v >> 7) as u8]
    }

    fn pan_messages(&self, ch: u8, out: &mut Vec<Message>) {
        let v = &self.voices[usize::from(ch)];
        let (l, r) = v.pan.unwrap_or((true, true));
        let s = 0xb0 | midi_channel(ch);
        let pan = match (l, r) {
            (true, false) => 0,
            (false, true) => 127,
            _ => 64,
        };
        let vol = if l || r {
            v.patch.map_or(100, |p| p.volume)
        } else {
            0
        };
        out.push([s, 10, pan]);
        out.push([s, 7, vol]);
    }

    /// The messages for `event`.
    pub fn translate(&mut self, event: Event) -> Vec<Message> {
        let mut out = Vec::new();
        match event {
            Event::On {
                ch,
                key,
                volume,
                timbre,
            } => {
                let mc = midi_channel(ch);
                let patch = self.map.patch(timbre, key);
                let velocity = 100;
                if let Timbre::Noise(kind) = timbre {
                    let drum = self.map.drum(kind);
                    let v = &mut self.voices[3];
                    for k in v.keys.drain(..) {
                        out.push([0x80 | mc, k, 0]);
                    }
                    v.keys.push(drum);
                    if v.patch.is_none() {
                        v.patch = Some(patch);
                        self.pan_messages(3, &mut out);
                    }
                    let vel = (40 + u32::from(volume.min(15)) * 87 / 15) as u8;
                    out.push([0x90 | mc, drum, vel]);
                    return out;
                }
                let key = key + 12.0 * f32::from(patch.octave);
                let k = key.round().clamp(0.0, 127.0) as u8;
                if self.voices[usize::from(ch)].patch != Some(patch) {
                    self.voices[usize::from(ch)].patch = Some(patch);
                    out.push([0xb0 | mc, 0, patch.bank]);
                    out.push([0xc0 | mc, patch.program, 0]);
                    self.pan_messages(ch, &mut out);
                }
                let v = &mut self.voices[usize::from(ch)];
                if v.keys.is_empty() {
                    v.first = key;
                    let [_, lo, hi] = Translator::bend(key - f32::from(k));
                    out.push([0xe0 | mc, lo, hi]);
                    out.push([0xb0 | mc, 11, Translator::expression(volume)]);
                }
                if !v.keys.contains(&k) {
                    v.keys.push(k);
                    out.push([0x90 | mc, k, velocity]);
                }
            }
            Event::Bend { ch, key } if ch < 3 => {
                let v = &self.voices[usize::from(ch)];
                if let (Some(&k0), Some(p)) = (v.keys.first(), v.patch) {
                    let key = key + 12.0 * f32::from(p.octave);
                    let [_, lo, hi] = Translator::bend(key - f32::from(k0));
                    out.push([0xe0 | midi_channel(ch), lo, hi]);
                }
            }
            Event::Volume { ch, volume } if ch < 3 => {
                out.push([0xb0 | midi_channel(ch), 11, Translator::expression(volume)]);
            }
            Event::Off { ch } => {
                let mc = midi_channel(ch);
                if let Some(v) = self.voices.get_mut(usize::from(ch)) {
                    // Drums ring out (their samples are one-shots).
                    if ch == 3 {
                        v.keys.clear();
                    }
                    for k in v.keys.drain(..) {
                        out.push([0x80 | mc, k, 0]);
                    }
                }
            }
            Event::Pan { ch, left, right } if ch < 4 => {
                self.voices[usize::from(ch)].pan = Some((left, right));
                if self.voices[usize::from(ch)].patch.is_some() {
                    self.pan_messages(ch, &mut out);
                }
            }
            Event::Master { left, right } => {
                self.master = [f32::from(left + 1) / 8.0, f32::from(right + 1) / 8.0];
            }
            _ => {}
        }
        out
    }

    /// Every sounding key off at once.
    pub fn silence(&mut self) -> Vec<Message> {
        let mut out = Vec::new();
        for ch in 0..4u8 {
            out.extend(self.translate(Event::Off { ch }));
        }
        out
    }
}

/// The SoundFont to use: the first `.sf2` in `music/` of the pack, else of the user directory.
pub fn find_soundfont(user: &Path, pack: Option<&Path>) -> Option<PathBuf> {
    let dirs = [pack.map(|p| p.join(DIR)), Some(user.join(DIR))];
    dirs.into_iter().flatten().find_map(|d| {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sf2")))
            .collect();
        files.sort();
        files.into_iter().next()
    })
}

/// The map: `music/instruments.toml` of the pack or the user directory, else the game's
/// (`builtin`), else the defaults; what is wrong in a file is reported and the next one taken.
pub fn load_map(user: Option<&Path>, pack: Option<&Path>, builtin: &str) -> Map {
    let files = [pack.map(|p| p.join(DIR)), user.map(|u| u.join(DIR))];
    for f in files.into_iter().flatten().map(|d| d.join(MAP_FILE)) {
        if let Ok(text) = std::fs::read_to_string(&f) {
            match Map::parse(&text) {
                Ok(m) => return m,
                Err(e) => eprintln!("{}: {e}", f.display()),
            }
        }
    }
    if builtin.is_empty() {
        return Map::default();
    }
    Map::parse(builtin).unwrap_or_else(|e| {
        eprintln!("the game's instrument map: {e}");
        Map::default()
    })
}

/// The synthesizer with its notes waiting for the samples they belong to.
pub struct Instruments {
    synth: rustysynth::Synthesizer,
    pub translator: Translator,
    queue: Vec<(usize, Event)>,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Instruments {
    /// The instruments of the SoundFont in `sf2` (its bytes), played by `map`.
    pub fn new(sf2: &[u8], map: Map) -> Result<Instruments, String> {
        let font = rustysynth::SoundFont::new(&mut std::io::Cursor::new(sf2))
            .map_err(|e| format!("SoundFont: {e:?}"))?;
        let settings = rustysynth::SynthesizerSettings::new(crate::AUDIO_RATE as i32);
        let mut synth = rustysynth::Synthesizer::new(&std::sync::Arc::new(font), &settings)
            .map_err(|e| format!("synthesizer: {e:?}"))?;
        let translator = Translator::new(map);
        for m in translator.setup() {
            send(&mut synth, m);
        }
        Ok(Instruments {
            synth,
            translator,
            queue: Vec::new(),
            left: Vec::new(),
            right: Vec::new(),
        })
    }

    /// The SoundFont at `path`.
    pub fn load(path: &Path, map: Map) -> Result<Instruments, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Instruments::new(&bytes, map)
    }

    fn apply(&mut self, e: Event) {
        for m in self.translator.translate(e) {
            send(&mut self.synth, m);
        }
    }

    /// Notes for the samples [`Instruments::mix`] gets next ([`crate::Host::music`]); notes
    /// still waiting from before (no samples came: fast forward) take effect first.
    pub fn notes(&mut self, events: &[(usize, Event)]) {
        for (_, e) in std::mem::take(&mut self.queue) {
            self.apply(e);
        }
        self.queue.extend_from_slice(events);
    }

    /// Everything stops sounding.
    pub fn silence(&mut self) {
        self.queue.clear();
        for m in self.translator.silence() {
            send(&mut self.synth, m);
        }
        self.synth.note_off_all(true);
    }

    /// The instruments played into `samples` (interleaved stereo), the notes at their places.
    pub fn mix(&mut self, samples: &mut [i16]) {
        let frames = samples.len() / 2;
        self.left.resize(frames, 0.0);
        self.right.resize(frames, 0.0);
        let queue = std::mem::take(&mut self.queue);
        let mut done = 0;
        let mut segments: Vec<(usize, usize, [f32; 2])> = Vec::new();
        for (at, e) in queue {
            let at = at.min(frames);
            if at > done {
                let (l, r) = (&mut self.left[done..at], &mut self.right[done..at]);
                self.synth.render(l, r);
                segments.push((done, at, self.translator.master));
                done = at;
            }
            self.apply(e);
        }
        if frames > done {
            self.synth
                .render(&mut self.left[done..frames], &mut self.right[done..frames]);
            segments.push((done, frames, self.translator.master));
        }
        let gain = self.translator.map.gain * LEVEL * 32767.0;
        for (from, to, master) in segments {
            for i in from..to {
                for (side, buf) in [&self.left, &self.right].into_iter().enumerate() {
                    let s = &mut samples[2 * i + side];
                    *s = soft_clip(f32::from(*s) + buf[i] * gain * master[side]);
                }
            }
        }
    }
}

/// A sample, its peaks above three quarters of the range bent towards the end of it rather than cut.
fn soft_clip(v: f32) -> i16 {
    const KNEE: f32 = 24_000.0;
    const ROOM: f32 = 32_767.0 - KNEE;
    let a = v.abs();
    let a = if a <= KNEE {
        a
    } else {
        KNEE + (a - KNEE) / (1.0 + (a - KNEE) / ROOM)
    };
    (a.copysign(v)) as i16
}

fn send(synth: &mut rustysynth::Synthesizer, [status, a, b]: Message) {
    synth.process_midi_message(
        i32::from(status & 15),
        i32::from(status & 0xf0),
        i32::from(a),
        i32::from(b),
    );
}

/// The notes as a standard MIDI file (format 0), each message at its sample (48 kHz):
/// `RC_MUSIC_MIDI`, to look at and listen to what the decoder makes.
pub fn midi_file(messages: &[(u64, Message)]) -> Vec<u8> {
    // 480 ticks a quarter at 120 beats a minute: 960 ticks a second.
    let ticks = |sample: u64| sample * 960 / u64::from(crate::AUDIO_RATE);
    let mut track = Vec::new();
    let vlq = |out: &mut Vec<u8>, mut v: u64| {
        let mut bytes = vec![(v & 0x7f) as u8];
        v >>= 7;
        while v > 0 {
            bytes.push(0x80 | (v & 0x7f) as u8);
            v >>= 7;
        }
        out.extend(bytes.iter().rev());
    };
    // Tempo: 500 000 µs a quarter.
    track.extend([0x00, 0xff, 0x51, 0x03, 0x07, 0xa1, 0x20]);
    let mut last = 0;
    for &(at, m) in messages {
        let t = ticks(at);
        vlq(&mut track, t.saturating_sub(last));
        last = t.max(last);
        let len = if matches!(m[0] & 0xf0, 0xc0 | 0xd0) {
            2
        } else {
            3
        };
        track.extend_from_slice(&m[..len]);
    }
    track.extend([0x00, 0xff, 0x2f, 0x00]);
    let mut f = Vec::new();
    f.extend(b"MThd");
    f.extend(6u32.to_be_bytes());
    f.extend([0, 0, 0, 1, 0x01, 0xe0]);
    f.extend(b"MTrk");
    f.extend((track.len() as u32).to_be_bytes());
    f.extend(track);
    f
}

/// Interleaved stereo samples at 48 kHz as a WAV file (`RC_WAV`).
pub fn wav_file(samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut f = Vec::with_capacity(44 + data as usize);
    f.extend(b"RIFF");
    f.extend((36 + data).to_le_bytes());
    f.extend(b"WAVEfmt ");
    f.extend(16u32.to_le_bytes());
    f.extend(1u16.to_le_bytes());
    f.extend(2u16.to_le_bytes());
    f.extend(crate::AUDIO_RATE.to_le_bytes());
    f.extend((crate::AUDIO_RATE * 4).to_le_bytes());
    f.extend(4u16.to_le_bytes());
    f.extend(16u16.to_le_bytes());
    f.extend(b"data");
    f.extend(data.to_le_bytes());
    for s in samples {
        f.extend(s.to_le_bytes());
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_map_reads() {
        let text = include_str!("../../assets/music/warioland3.toml");
        let m = Map::parse(text).unwrap();
        assert_eq!(m.channels, 0b0111);
        assert!(Map::parse("nope = 1").is_err());
        assert!(Map::parse("[square]\nduty50 = { program = 0 }").is_err());
        let m = Map::parse("channels = [1, 4]\n[square]\nduty50 = { program = 1, octave = -1 }\n[waves]\n\"0000beef\" = { program = 33 }").unwrap();
        assert_eq!(m.channels, 0b1001);
        assert_eq!(m.square[2].program, 0);
        assert_eq!(m.square[2].octave, -1);
        assert_eq!(m.waves[&0xbeef].program, 32);
    }

    #[test]
    fn notes_become_messages() {
        let mut t = Translator::new(Map::default());
        let on = t.translate(Event::On {
            ch: 1,
            key: 60.25,
            volume: 15,
            timbre: Timbre::Square(2),
        });
        // The flute, the bend a quarter semitone up, full expression, the key.
        assert!(on.contains(&[0xc1, 73, 0]));
        assert!(on.contains(&[0xb1, 11, 127]));
        assert_eq!(*on.last().unwrap(), [0x91, 60, 100]);
        let bend = on.iter().find(|m| m[0] == 0xe1).unwrap();
        let v = u16::from(bend[1]) | (u16::from(bend[2]) << 7);
        assert_eq!(v, 8192 + 171);
        // A bend to 61: a semitone above the key.
        let b = t.translate(Event::Bend { ch: 1, key: 61.0 });
        let v = u16::from(b[0][1]) | (u16::from(b[0][2]) << 7);
        assert_eq!(v, 8192 + 683);
        // A chord's second key, then all off.
        let c = t.translate(Event::On {
            ch: 1,
            key: 64.0,
            volume: 15,
            timbre: Timbre::Square(2),
        });
        assert_eq!(c, vec![[0x91, 64, 100]]);
        let off = t.translate(Event::Off { ch: 1 });
        assert_eq!(off, vec![[0x81, 60, 0], [0x81, 64, 0]]);
        // The noise on the drums' channel.
        let d = t.translate(Event::On {
            ch: 3,
            key: 60.0,
            volume: 15,
            timbre: Timbre::Noise(NoiseKind::Snare),
        });
        assert_eq!(*d.last().unwrap(), [0x99, 38, 127]);
    }

    /// The SoundFont of `RC_TEST_SOUNDFONT` (none is in the repository: the test does nothing
    /// without one) plays A at 440 Hz where the decoder says so, and bends it.
    #[test]
    fn a_soundfont_plays_the_key_asked_for() {
        let Some(path) = std::env::var_os("RC_TEST_SOUNDFONT") else {
            return;
        };
        let mut i = Instruments::load(Path::new(&path), Map::default()).unwrap();
        // The left side's period by autocorrelation: the first lag (from 120 Hz to 2.4 kHz) that
        // comes near the best.
        let pitch = |s: &[i16]| {
            let x: Vec<f32> = s.iter().step_by(2).map(|&v| f32::from(v)).collect();
            let corr = |lag: usize| -> f32 {
                x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f32>() / (x.len() - lag) as f32
            };
            let c: Vec<(usize, f32)> = (20..400).map(|l| (l, corr(l))).collect();
            let best = c.iter().map(|&(_, v)| v).fold(f32::MIN, f32::max);
            // The peak's top: from the first lag near the best, on while it rises.
            let mut i = c.iter().position(|&(_, v)| v >= 0.9 * best).unwrap();
            while i + 1 < c.len() && c[i + 1].1 > c[i].1 {
                i += 1;
            }
            crate::AUDIO_RATE as f32 / c[i].0 as f32
        };
        let on = Event::On {
            ch: 1,
            key: 69.0,
            volume: 15,
            timbre: Timbre::Square(2),
        };
        i.notes(&[(0, on)]);
        let mut s = vec![0i16; 2 * 4800];
        i.mix(&mut s);
        // The attack, then a tenth of a second held.
        let mut s = vec![0i16; 2 * 4800];
        i.mix(&mut s);
        let hz = pitch(&s);
        assert!((hz - 440.0).abs() < 15.0, "{hz}");
        assert!(s.iter().map(|x| x.unsigned_abs()).max().unwrap() > 1000);
        i.notes(&[(0, Event::Bend { ch: 1, key: 81.0 })]);
        let mut s = vec![0i16; 2 * 9600];
        i.mix(&mut s);
        let hz = pitch(&s[2 * 4800..]);
        assert!((hz - 880.0).abs() < 30.0, "{hz}");
        i.notes(&[(0, Event::Off { ch: 1 })]);
        let held = s.iter().map(|x| x.unsigned_abs()).max().unwrap();
        let mut s = vec![0i16; 2 * 48000];
        i.mix(&mut s);
        // A second later, the release and the reverb's tail faded.
        let tail = s[2 * 40000..]
            .iter()
            .map(|x| x.unsigned_abs())
            .max()
            .unwrap();
        assert!(tail < held / 20, "{tail} of {held}");
    }

    #[test]
    fn peaks_bend_rather_than_break() {
        assert_eq!(soft_clip(1000.0), 1000);
        assert_eq!(soft_clip(-24_000.0), -24_000);
        assert!(soft_clip(40_000.0) < 32_767 && soft_clip(40_000.0) > 28_000);
        assert!(soft_clip(1e9) > 32_000 && soft_clip(-1e9) >= -32_767);
        assert!(soft_clip(30_000.0) < soft_clip(31_000.0));
    }

    #[test]
    fn a_midi_file_has_its_header_and_track() {
        let f = midi_file(&[(0, [0x90, 60, 100]), (48_000, [0x80, 60, 0])]);
        assert_eq!(&f[..4], b"MThd");
        assert_eq!(&f[14..18], b"MTrk");
        // One second is 960 ticks: 0x87 0x40.
        assert!(f.windows(4).any(|w| w == [0x87, 0x40, 0x80, 60]));
        assert_eq!(wav_file(&[0, 0]).len(), 48);
    }
}
