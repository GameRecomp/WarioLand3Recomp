// SPDX-License-Identifier: MIT
//! Notes from the sound unit's register writes (docs/PLAN.md M6d, layer 2): what an instrument
//! needs to play a channel again, read from nothing but the hardware's registers, so it holds for
//! any game.
//!
//! Per channel: a trigger (NRx4 bit 7) starts a note, at the pitch of its 11-bit frequency
//! (squares 131 072 / (2048 − x) Hz, the wave channel half that) as a MIDI key with its fraction;
//! a frequency written without a trigger moves the sounding note (a bend: vibrato, a slide, the
//! chip's own way of an arpeggio), and when the same two or three keys alternate quickly the note
//! becomes a chord of them (if asked). The loudness follows the envelope (NRx2) or the wave
//! channel's level (NR32); a note ends when its envelope reaches 0, its DAC is switched off, its
//! length runs out, the power goes, or the channel is triggered again. The timbre comes from the
//! duty, the wave's 32 samples (their harmonics) or the noise's clock. A trigger that stays silent
//! (volume 0, no rise) only ends the note; a trigger with nothing new but the envelope (no
//! frequency written since the last) at the key that sounds starts its loudness over: engines make
//! their own envelopes so, and an instrument should not strike again.
//!
//! What it cannot place stays the chip's (the channel is not muted for that note): the first
//! channel's sweep at work, a key out of the instruments' range, a wave rewritten while it plays
//! (a voice, a sample), a channel the game says an effect holds ([`Decoder::set_held`]).
//!
//! Time is the APU's dot (4 194 304 a second); events come out in order of it.

/// Dots a second (the APU's clock).
pub const DOTS_PER_SECOND: u64 = 4_194_304;

/// A register write as the APU saw it: FF10..FF26 or wave RAM (FF30..FF3F), at its dot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegWrite {
    pub dot: u64,
    pub addr: u16,
    pub value: u8,
}

/// The wave channel's shape, from the harmonics of its 32 samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaveShape {
    /// Nearly the fundamental alone (a sine, a triangle).
    Soft,
    /// Odd harmonics (a square, a pulse at half).
    Hollow,
    /// Many harmonics (a saw, a narrow pulse).
    Bright,
}

/// The noise channel's sound, by its clock and envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoiseKind {
    /// A low clock: a thump.
    Kick,
    /// A middle clock: a snare.
    Snare,
    /// A high clock, short: a closed hi-hat.
    Hat,
    /// A high clock that lasts: a cymbal.
    Cymbal,
}

/// What a note sounds like on the chip: the instrument map's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timbre {
    /// A square at a duty of 12.5, 25, 50 or 75 % (0..=3, as NRx1 has it).
    Square(u8),
    /// The wave channel: its shape, and an id of its samples (FNV-1a of wave RAM).
    Wave { shape: WaveShape, id: u32 },
    /// The noise channel.
    Noise(NoiseKind),
}

/// What happens to a channel's music.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// A note starts at `key` (MIDI, with a fraction: 69.0 is A at 440 Hz), loudness `volume`
    /// (0..=15). While the channel sounds already (a chord), a further key.
    On {
        ch: u8,
        key: f32,
        volume: u8,
        timbre: Timbre,
    },
    /// The channel's pitch moves: its first key is at `key` now (the others move with it).
    Bend { ch: u8, key: f32 },
    /// The channel's loudness (0..=15): the envelope's steps, the wave channel's level.
    Volume { ch: u8, volume: u8 },
    /// Every key of the channel ends.
    Off { ch: u8 },
    /// Where the channel is heard (NR51).
    Pan { ch: u8, left: bool, right: bool },
    /// The master volume of each side (NR50), 0..=7.
    Master { left: u8, right: u8 },
}

/// An event at its dot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timed {
    pub dot: u64,
    pub event: Event,
}

/// A frequency change waits this long for its other half (NRx3 and NRx4 are written one after the
/// other) before it counts.
const SETTLE: u64 = 256;
/// The envelope steps at 64 Hz times its pace.
const ENV_DOTS: u64 = DOTS_PER_SECOND / 64;
/// The length counter steps at 256 Hz.
const LEN_DOTS: u64 = DOTS_PER_SECOND / 256;
/// A bend reaches this far (semitones) from the key the note started at; beyond, a new note.
pub const BEND_RANGE: f32 = 12.0;
/// The keys instruments are asked to play; beyond, the chip plays.
const KEYS: std::ops::RangeInclusive<f32> = 12.0..=120.0;
/// A change of at least this (semitones) without a trigger is a jump (an arpeggio's step).
const JUMP: f32 = 1.0;
/// Jumps closer than this to each other (three frames) belong to one arpeggio.
const ARP_GAP: u64 = 3 * 70224;
/// Jumps in a row among two or three keys that make a chord.
const ARP_JUMPS: u32 = 3;
/// Keys this close (semitones) are the same key of a chord.
const SAME_KEY: f32 = 0.35;

#[derive(Debug, Clone)]
struct Note {
    /// The key the note started at; where its pitch is now.
    base: f32,
    pitch: f32,
    volume: u8,
    env_up: bool,
    env_period: u8,
    next_env: Option<u64>,
    end: Option<u64>,
    timbre: Timbre,
    /// The arpeggio's keys seen, its jumps in a row and the last one's dot; a chord once
    /// recognised.
    keys: Vec<f32>,
    jumps: u32,
    last_jump: u64,
    chord: bool,
}

#[derive(Debug, Clone, Default)]
struct Chan {
    freq: u16,
    /// A frequency written without a trigger, since this dot.
    pending: Option<u64>,
    /// The frequency was written since the last trigger.
    fresh: bool,
    /// The note the instruments play.
    note: Option<Note>,
    /// The channel's latest note is the chip's (not muted).
    chip: bool,
}

/// The decoder: fed every register write in order ([`Decoder::write`]), it keeps the notes
/// ([`Decoder::take`]) and says which channels the chip should keep quiet ([`Decoder::mute`]).
#[derive(Debug, Clone)]
pub struct Decoder {
    /// The channels whose notes instruments play (bit 0: channel 1).
    convert: u8,
    /// The channels an effect holds now (the game's knowledge): the chip's.
    held: u8,
    /// Arpeggios become chords.
    chords: bool,
    regs: [u8; 0x17],
    wave: [u8; 16],
    power: bool,
    ch: [Chan; 4],
    out: Vec<Timed>,
    mute: u8,
}

/// The key of `hz` (69.0 = 440 Hz).
pub fn key_of(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// FNV-1a of the wave's 16 bytes: its id in an instrument map.
pub fn wave_id(wave: &[u8; 16]) -> u32 {
    wave.iter().fold(0x811c_9dc5u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The shape of a wave by its harmonics' energy (the first 15).
pub fn wave_shape(wave: &[u8; 16]) -> WaveShape {
    let s: Vec<f32> = (0..32)
        .map(|i| {
            let b = wave[i / 2];
            f32::from(if i % 2 == 0 { b >> 4 } else { b & 15 })
        })
        .collect();
    let mut energy = [0f32; 16];
    for (h, e) in energy.iter_mut().enumerate().skip(1) {
        let (mut re, mut im) = (0f32, 0f32);
        for (i, x) in s.iter().enumerate() {
            let a = std::f32::consts::TAU * (h * i) as f32 / 32.0;
            re += x * a.cos();
            im -= x * a.sin();
        }
        *e = re * re + im * im;
    }
    let total: f32 = energy.iter().sum();
    if total <= f32::EPSILON {
        return WaveShape::Soft;
    }
    let even: f32 = energy.iter().step_by(2).sum();
    if energy[1] / total > 0.9 {
        WaveShape::Soft
    } else if even / total < 0.1 {
        WaveShape::Hollow
    } else {
        WaveShape::Bright
    }
}

/// The noise's clock in Hz from NR43, and its kind given the envelope's pace (0: none).
pub fn noise_kind(nr43: u8, env_period: u8) -> (f32, NoiseKind) {
    let shift = nr43 >> 4;
    let r = f32::from(nr43 & 7).max(0.5);
    let hz = 262_144.0 / r / f32::from(1u16 << shift.min(15));
    let kind = if hz < 4096.0 {
        NoiseKind::Kick
    } else if hz < 32_768.0 {
        NoiseKind::Snare
    } else if env_period == 0 || env_period >= 4 {
        NoiseKind::Cymbal
    } else {
        NoiseKind::Hat
    };
    (hz, kind)
}

impl Decoder {
    /// A decoder for the channels `convert` (bit 0: channel 1), starting from the registers as
    /// they are (FF10..FF26 as written, wave RAM, the power).
    pub fn new(convert: u8, regs: &[u8; 0x17], wave: &[u8; 16], power: bool) -> Decoder {
        let mut d = Decoder {
            convert: convert & 15,
            held: 0,
            chords: true,
            regs: *regs,
            wave: *wave,
            power,
            ch: Default::default(),
            out: Vec::new(),
            mute: 0,
        };
        for (c, ch) in d.ch.iter_mut().enumerate() {
            // What sounds now began before the decoder: the chip's until the next trigger.
            ch.chip = true;
            if c < 3 {
                let base = 0x03 + 5 * c;
                ch.freq = u16::from(regs[base]) | (u16::from(regs[base + 1] & 7) << 8);
            }
        }
        d
    }

    /// Arpeggios kept as chords (else played as the chip does, a bend each step).
    pub fn set_chords(&mut self, on: bool) {
        self.chords = on;
    }

    /// The channels whose notes the instruments play.
    pub fn convert(&self) -> u8 {
        self.convert
    }

    /// The channels the chip should keep quiet: the instruments play them.
    pub fn mute(&self) -> u8 {
        self.mute
    }

    /// The channels an effect holds from dot `now` on (the game's sound engine knows): their
    /// notes stay the chip's, a note the instruments play there ends.
    pub fn set_held(&mut self, mask: u8, now: u64) {
        let newly = mask & !self.held;
        self.held = mask;
        if newly != 0 {
            self.advance(now);
            for c in 0..4 {
                if newly & (1 << c) != 0 && self.ch[c].note.is_some() {
                    self.end(c, now);
                    self.ch[c].chip = true;
                }
            }
            self.update_mute();
        }
    }

    /// The events up to dot `now`, in order.
    pub fn take(&mut self, now: u64) -> Vec<Timed> {
        self.advance(now);
        self.out.sort_by_key(|t| t.dot);
        std::mem::take(&mut self.out)
    }

    fn emit(&mut self, dot: u64, event: Event) {
        self.out.push(Timed { dot, event });
    }

    fn update_mute(&mut self) {
        let mut m = 0;
        for c in 0..4 {
            if self.convert & (1 << c) != 0 && !self.ch[c].chip {
                m |= 1 << c;
            }
        }
        self.mute = m;
    }

    /// A register write (FF10..FF26, FF30..FF3F), in order.
    pub fn write(&mut self, w: RegWrite) {
        self.advance(w.dot);
        let t = w.dot;
        let v = w.value;
        match w.addr {
            0xff30..=0xff3f => {
                self.wave[usize::from(w.addr - 0xff30)] = v;
                // Rewritten while it plays: a sample (a voice), the chip's.
                if self.ch[2].note.is_some() {
                    self.end(2, t);
                    self.ch[2].chip = true;
                }
            }
            0xff26 => {
                let on = v & 0x80 != 0;
                if self.power && !on {
                    for c in 0..4 {
                        self.end(c, t);
                        self.ch[c].freq = 0;
                        self.ch[c].pending = None;
                    }
                    self.regs = [0; 0x17];
                    self.emit(t, Event::Master { left: 0, right: 0 });
                }
                self.power = on;
            }
            0xff10..=0xff25 if self.power => {
                let old = self.regs[usize::from(w.addr - 0xff10)];
                self.regs[usize::from(w.addr - 0xff10)] = v;
                self.register(w.addr, old, v, t);
            }
            _ => {}
        }
        self.update_mute();
    }

    fn register(&mut self, addr: u16, old: u8, v: u8, t: u64) {
        let lo = |f: u16| (f & 0x700) | u16::from(v);
        let hi = |f: u16| (f & 0xff) | (u16::from(v & 7) << 8);
        match addr {
            // The DACs: off ends the note.
            0xff12 | 0xff17 | 0xff21 if v & 0xf8 == 0 => {
                let c = usize::from((addr - 0xff12) / 5);
                self.end(c, t);
            }
            0xff1a if v & 0x80 == 0 => self.end(2, t),
            0xff1c => {
                if let Some(n) = &mut self.ch[2].note {
                    n.volume = wave_volume(v);
                    let volume = n.volume;
                    self.emit(t, Event::Volume { ch: 2, volume });
                }
            }
            0xff13 | 0xff18 | 0xff1d => {
                let c = usize::from((addr - 0xff13) / 5);
                self.ch[c].freq = lo(self.ch[c].freq);
                self.ch[c].pending.get_or_insert(t);
                self.ch[c].fresh = true;
            }
            0xff14 | 0xff19 | 0xff1e | 0xff23 => {
                let c = usize::from((addr - 0xff14) / 5);
                if c < 3 {
                    let f = hi(self.ch[c].freq);
                    if f != self.ch[c].freq {
                        self.ch[c].pending.get_or_insert(t);
                    }
                    self.ch[c].freq = f;
                    if v & 0x80 == 0 {
                        self.ch[c].fresh = true;
                    }
                }
                if v & 0x80 != 0 {
                    self.ch[c].pending = None;
                    self.trigger(c, t);
                }
            }
            0xff24 if v != old => self.emit(
                t,
                Event::Master {
                    left: (v >> 4) & 7,
                    right: v & 7,
                },
            ),
            0xff25 => {
                for c in 0..4u8 {
                    let bits = |x: u8| (x >> c) & 0x11;
                    if bits(v) != bits(old) {
                        self.emit(
                            t,
                            Event::Pan {
                                ch: c,
                                left: v & (0x10 << c) != 0,
                                right: v & (1 << c) != 0,
                            },
                        );
                    }
                }
            }
            _ => {}
        }
    }

    /// The pitch of channel `c` (0..=2) now.
    fn key(&self, c: usize) -> f32 {
        let x = 2048.0 - f32::from(self.ch[c].freq);
        let hz = if c == 2 { 65_536.0 } else { 131_072.0 } / x;
        key_of(hz)
    }

    fn trigger(&mut self, c: usize, t: u64) {
        let fresh = std::mem::take(&mut self.ch[c].fresh);
        let regs = self.regs;
        let r = |a: u16| regs[usize::from(a - 0xff10)];
        let (env, dac) = match c {
            0 => (r(0xff12), r(0xff12) & 0xf8 != 0),
            1 => (r(0xff17), r(0xff17) & 0xf8 != 0),
            2 => (0, r(0xff1a) & 0x80 != 0),
            _ => (r(0xff21), r(0xff21) & 0xf8 != 0),
        };
        if !dac {
            self.end(c, t);
            return;
        }
        let (key, timbre) = match c {
            0 | 1 => (
                self.key(c),
                Timbre::Square(r(if c == 0 { 0xff11 } else { 0xff16 }) >> 6),
            ),
            2 => (
                self.key(2),
                Timbre::Wave {
                    shape: wave_shape(&self.wave),
                    id: wave_id(&self.wave),
                },
            ),
            _ => {
                let (hz, kind) = noise_kind(r(0xff22), env & 7);
                (key_of(hz / 64.0).clamp(24.0, 108.0), Timbre::Noise(kind))
            }
        };
        let volume = if c == 2 {
            wave_volume(r(0xff1c))
        } else {
            env >> 4
        };
        // Silent and staying so (a way to stop a channel): the note ends, nothing starts.
        if c != 2 && volume == 0 && (env & 8 == 0 || env & 7 == 0) {
            self.end(c, t);
            return;
        }
        let len_on = r(0xff14 + 5 * c as u16) & 0x40 != 0;
        let end = len_on.then(|| {
            let steps = if c == 2 {
                256 - u64::from(r(0xff1b))
            } else {
                64 - u64::from(r(0xff11 + 5 * c as u16) & 0x3f)
            };
            t + steps * LEN_DOTS
        });
        let (env_up, env_period) = if c == 2 {
            (false, 0)
        } else {
            (env & 8 != 0, env & 7)
        };
        let steps = env_period != 0 && !(env_up && volume == 15);
        let next_env = steps.then(|| t + u64::from(env_period) * ENV_DOTS);
        // Triggered again with only the envelope new (no frequency written since), at the key it
        // plays: the loudness starts over (an engine's own envelope), not a new note.
        if let Some(n) = self.ch[c]
            .note
            .as_mut()
            .filter(|n| c < 3 && !fresh && (n.pitch - key).abs() < SAME_KEY && n.timbre == timbre)
        {
            n.volume = volume;
            (n.env_up, n.env_period, n.next_env, n.end) = (env_up, env_period, next_env, end);
            self.emit(
                t,
                Event::Volume {
                    ch: c as u8,
                    volume,
                },
            );
            return;
        }
        self.end(c, t);
        // The sweep at work: a sliding effect, the chip's.
        let sweep = c == 0 && r(0xff10) & 0x07 != 0 && r(0xff10) & 0x70 != 0;
        let convert = self.convert & !self.held & (1 << c) != 0 && !sweep && KEYS.contains(&key);
        self.ch[c].chip = !convert;
        if !convert {
            return;
        }
        self.ch[c].note = Some(Note {
            base: key,
            pitch: key,
            volume,
            env_up,
            env_period,
            next_env,
            end,
            timbre,
            keys: vec![key],
            jumps: 0,
            last_jump: t,
            chord: false,
        });
        self.emit(
            t,
            Event::On {
                ch: c as u8,
                key,
                volume,
                timbre,
            },
        );
    }

    /// The note of channel `c` ends at `t` (if one sounds).
    fn end(&mut self, c: usize, t: u64) {
        if self.ch[c].note.take().is_some() {
            self.emit(t, Event::Off { ch: c as u8 });
        }
    }

    /// Everything due up to `now`: settled frequency changes, envelope steps, lengths running
    /// out, earliest first.
    fn advance(&mut self, now: u64) {
        loop {
            // The earliest thing due, per channel: (dot, channel, what: 0 pitch, 1 envelope, 2 end).
            let mut next: Option<(u64, usize, u8)> = None;
            for (c, ch) in self.ch.iter().enumerate() {
                let mut cand = |dot: u64, what: u8| {
                    if dot <= now && next.is_none_or(|(d, _, _)| dot < d) {
                        next = Some((dot, c, what));
                    }
                };
                if let Some(p) = ch.pending {
                    if p + SETTLE <= now {
                        cand(p, 0);
                    }
                }
                if let Some(n) = &ch.note {
                    if let Some(e) = n.next_env {
                        cand(e, 1);
                    }
                    if let Some(e) = n.end {
                        cand(e, 2);
                    }
                }
            }
            let Some((dot, c, what)) = next else { return };
            match what {
                0 => {
                    self.ch[c].pending = None;
                    if c < 3 {
                        self.moved(c, dot);
                    }
                }
                1 => self.env_step(c, dot),
                _ => self.end(c, dot),
            }
        }
    }

    fn env_step(&mut self, c: usize, t: u64) {
        let Some(n) = &mut self.ch[c].note else {
            return;
        };
        if n.env_up {
            n.volume = (n.volume + 1).min(15);
        } else {
            n.volume = n.volume.saturating_sub(1);
        }
        let done = (n.env_up && n.volume == 15) || n.volume == 0;
        n.next_env = (!done).then(|| t + u64::from(n.env_period) * ENV_DOTS);
        let volume = n.volume;
        if volume == 0 && !n.env_up {
            self.end(c, t);
        } else {
            self.emit(
                t,
                Event::Volume {
                    ch: c as u8,
                    volume,
                },
            );
        }
    }

    /// The frequency of channel `c` changed without a trigger at `t`.
    fn moved(&mut self, c: usize, t: u64) {
        let k = self.key(c);
        let chords = self.chords;
        let Some(n) = &mut self.ch[c].note else {
            return;
        };
        let ch = c as u8;
        if n.chord {
            if n.keys.iter().any(|x| (x - k).abs() < SAME_KEY) {
                // The arpeggio goes on: the chord holds.
                return;
            }
            return self.renew(c, k, t);
        }
        if (k - n.pitch).abs() >= JUMP {
            n.jumps = if t - n.last_jump <= ARP_GAP {
                n.jumps + 1
            } else {
                1
            };
            n.last_jump = t;
            if !n.keys.iter().any(|x| (x - k).abs() < SAME_KEY) {
                n.keys.push(k);
            }
            if n.keys.len() > 3 {
                // Not an arpeggio of a chord: a run, a slide in steps.
                n.keys = vec![n.pitch, k];
                n.jumps = 1;
            }
            if chords && n.jumps >= ARP_JUMPS && n.keys.len() >= 2 {
                n.chord = true;
                n.pitch = n.base;
                let (base, extra) = (n.base, n.keys.clone());
                let (volume, timbre) = (n.volume, n.timbre);
                self.emit(t, Event::Bend { ch, key: base });
                for key in extra.into_iter().filter(|x| (x - base).abs() >= SAME_KEY) {
                    self.emit(
                        t,
                        Event::On {
                            ch,
                            key,
                            volume,
                            timbre,
                        },
                    );
                }
                return;
            }
        }
        if (k - n.base).abs() <= BEND_RANGE {
            n.pitch = k;
            self.emit(t, Event::Bend { ch, key: k });
        } else {
            self.renew(c, k, t);
        }
    }

    /// The note of channel `c` ends and one at `key` starts, as loud, with the same envelope.
    fn renew(&mut self, c: usize, key: f32, t: u64) {
        let Some(mut n) = self.ch[c].note.take() else {
            return;
        };
        let ch = c as u8;
        self.emit(t, Event::Off { ch });
        if !KEYS.contains(&key) {
            // Out of the instruments' reach: the chip's from here.
            self.ch[c].chip = true;
            self.update_mute();
            return;
        }
        n.base = key;
        n.pitch = key;
        n.keys = vec![key];
        n.jumps = 0;
        n.chord = false;
        self.emit(
            t,
            Event::On {
                ch,
                key,
                volume: n.volume,
                timbre: n.timbre,
            },
        );
        self.ch[c].note = Some(n);
    }
}

/// The wave channel's level (NR32) as a loudness 0..=15.
fn wave_volume(nr32: u8) -> u8 {
    [0, 15, 8, 4][usize::from((nr32 >> 5) & 3)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A decoder of every channel, powered, as after the boot ROM.
    fn decoder() -> Decoder {
        let mut regs = [0u8; 0x17];
        regs[0x14] = 0x77;
        regs[0x15] = 0xff;
        regs[0x16] = 0x80;
        Decoder::new(0b1111, &regs, &[0; 16], true)
    }

    fn w(d: &mut Decoder, dot: u64, addr: u16, value: u8) {
        d.write(RegWrite { dot, addr, value });
    }

    /// Channel 2 plays frequency `f` at dot `t` (envelope `env`, duty 50 %).
    fn play2(d: &mut Decoder, t: u64, f: u16, env: u8) {
        w(d, t, 0xff16, 0x80);
        w(d, t + 4, 0xff17, env);
        w(d, t + 8, 0xff18, f as u8);
        w(d, t + 12, 0xff19, 0x80 | (f >> 8) as u8);
    }

    /// The square register value for `key`.
    fn freq_of(key: f32) -> u16 {
        let hz = 440.0 * 2f32.powf((key - 69.0) / 12.0);
        (2048.0 - 131_072.0 / hz).round() as u16
    }

    fn ons(ev: &[Timed]) -> Vec<f32> {
        ev.iter()
            .filter_map(|t| match t.event {
                Event::On { key, .. } => Some(key),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn pitch_to_keys() {
        assert!((key_of(440.0) - 69.0).abs() < 1e-4);
        assert!((key_of(261.6256) - 60.0).abs() < 1e-3);
        // 1750: 131072 / 298 = 439.8 Hz, a little under A.
        let mut d = decoder();
        play2(&mut d, 0, 1750, 0xf0);
        let ev = d.take(100);
        let k = ons(&ev)[0];
        assert!((k - 69.0).abs() < 0.02, "{k}");
        assert_eq!(d.mute(), 0b0010);
    }

    #[test]
    fn a_scale_is_eight_notes_each_ending_the_one_before() {
        let mut d = decoder();
        let scale = [60, 62, 64, 65, 67, 69, 71, 72];
        for (i, k) in scale.iter().enumerate() {
            play2(&mut d, i as u64 * 20_000, freq_of(*k as f32), 0xf0);
        }
        let ev = d.take(200_000);
        let keys: Vec<i32> = ons(&ev).iter().map(|k| k.round() as i32).collect();
        assert_eq!(keys, scale);
        let offs = ev
            .iter()
            .filter(|t| matches!(t.event, Event::Off { .. }))
            .count();
        assert_eq!(offs, 7);
        // Duty 50 %.
        assert!(ev
            .iter()
            .all(|t| !matches!(t.event, Event::On { timbre, .. } if timbre != Timbre::Square(2))));
    }

    #[test]
    fn a_vibrato_bends_without_new_notes() {
        let mut d = decoder();
        let f = freq_of(69.0);
        play2(&mut d, 0, f, 0xf0);
        for i in 1..20u64 {
            let x = if i % 2 == 0 { f + 3 } else { f - 3 };
            // Low byte only: the high byte stays.
            w(&mut d, i * 70_224, 0xff18, x as u8);
        }
        let ev = d.take(2_000_000);
        assert_eq!(ons(&ev).len(), 1);
        let bends: Vec<f32> = ev
            .iter()
            .filter_map(|t| match t.event {
                Event::Bend { key, .. } => Some(key),
                _ => None,
            })
            .collect();
        assert_eq!(bends.len(), 19);
        assert!(bends.iter().all(|k| (k - 69.0).abs() < 0.5), "{bends:?}");
    }

    #[test]
    fn the_two_halves_of_a_frequency_are_one_change() {
        let mut d = decoder();
        play2(&mut d, 0, freq_of(60.0), 0xf0);
        // To 67 by both registers, a few dots apart: no bend to the half-written pitch.
        let f = freq_of(67.0);
        w(&mut d, 50_000, 0xff18, f as u8);
        w(&mut d, 50_020, 0xff19, (f >> 8) as u8);
        let ev = d.take(60_000);
        let bends: Vec<f32> = ev
            .iter()
            .filter_map(|t| match t.event {
                Event::Bend { key, .. } => Some(key),
                _ => None,
            })
            .collect();
        assert_eq!(bends.len(), 1, "{ev:?}");
        assert!((bends[0] - 67.0).abs() < 0.05);
    }

    #[test]
    fn an_arpeggio_becomes_a_chord() {
        let mut d = decoder();
        let keys = [60.0, 64.0, 67.0];
        play2(&mut d, 0, freq_of(60.0), 0xf0);
        for i in 1..12u64 {
            let f = freq_of(keys[(i % 3) as usize]);
            w(&mut d, i * 70_224, 0xff18, f as u8);
            w(&mut d, i * 70_224 + 12, 0xff19, (f >> 8) as u8);
        }
        let ev = d.take(1_000_000);
        let mut on: Vec<i32> = ons(&ev).iter().map(|k| k.round() as i32).collect();
        on.sort();
        assert_eq!(on, [60, 64, 67], "{ev:?}");
        // Without chords: one note, bent at each step.
        let mut d = decoder();
        d.set_chords(false);
        play2(&mut d, 0, freq_of(60.0), 0xf0);
        for i in 1..12u64 {
            let f = freq_of(keys[(i % 3) as usize]);
            w(&mut d, i * 70_224, 0xff18, f as u8);
            w(&mut d, i * 70_224 + 12, 0xff19, (f >> 8) as u8);
        }
        assert_eq!(ons(&d.take(1_000_000)).len(), 1);
    }

    #[test]
    fn a_slide_bends_then_starts_anew_beyond_the_range() {
        let mut d = decoder();
        play2(&mut d, 0, freq_of(48.0), 0xf0);
        // Up two octaves in quarter semitones, a step a frame.
        for i in 1..=96u64 {
            let f = freq_of(48.0 + i as f32 * 0.25);
            w(&mut d, i * 70_224, 0xff18, f as u8);
            w(&mut d, i * 70_224 + 12, 0xff19, (f >> 8) as u8);
        }
        let ev = d.take(10_000_000);
        let on = ons(&ev);
        assert_eq!(on.len(), 2, "{on:?}");
        assert!((on[1] - 60.25).abs() < 0.1, "{on:?}");
    }

    #[test]
    fn an_envelope_fades_to_silence_and_ends_the_note() {
        let mut d = decoder();
        // Volume 4, down, pace 1: four steps of 1/64 s.
        play2(&mut d, 0, freq_of(60.0), 0x41);
        let ev = d.take(DOTS_PER_SECOND);
        let vols: Vec<u8> = ev
            .iter()
            .filter_map(|t| match t.event {
                Event::Volume { volume, .. } => Some(volume),
                _ => None,
            })
            .collect();
        assert_eq!(vols, [3, 2, 1]);
        let off = ev
            .iter()
            .find(|t| matches!(t.event, Event::Off { .. }))
            .unwrap();
        assert_eq!(off.dot, 12 + 4 * ENV_DOTS);
    }

    #[test]
    fn a_trigger_with_only_a_new_envelope_is_the_same_note() {
        let mut d = decoder();
        play2(&mut d, 0, freq_of(64.0), 0x51);
        // Again at volume 2, the frequency not written: louder again, no new note.
        w(&mut d, 50_000, 0xff17, 0x21);
        w(&mut d, 50_004, 0xff19, 0x80 | (freq_of(64.0) >> 8) as u8);
        let ev = d.take(60_000);
        assert_eq!(ons(&ev).len(), 1, "{ev:?}");
        assert!(ev
            .iter()
            .any(|t| t.dot == 50_004 && t.event == Event::Volume { ch: 1, volume: 2 }));
        // The same key with its frequency written: a new note (a repeated one).
        play2(&mut d, 100_000, freq_of(64.0), 0x51);
        assert_eq!(ons(&d.take(110_000)).len(), 1);
        // A silent trigger (volume 0, no rise) ends the note and starts none.
        w(&mut d, 120_000, 0xff17, 0x08);
        w(&mut d, 120_004, 0xff19, 0x80);
        let ev = d.take(130_000);
        assert!(ons(&ev).is_empty());
        assert!(ev.iter().any(|t| t.event == Event::Off { ch: 1 }));
    }

    #[test]
    fn the_length_ends_a_note() {
        let mut d = decoder();
        w(&mut d, 0, 0xff17, 0xf0);
        w(&mut d, 0, 0xff16, 0x80 | 60); // 4 steps of 1/256 s
        w(&mut d, 0, 0xff18, 0);
        w(&mut d, 0, 0xff19, 0xc7);
        let ev = d.take(DOTS_PER_SECOND);
        let off = ev
            .iter()
            .find(|t| matches!(t.event, Event::Off { .. }))
            .unwrap();
        assert_eq!(off.dot, 4 * LEN_DOTS);
    }

    #[test]
    fn the_dac_and_the_power_end_notes() {
        let mut d = decoder();
        play2(&mut d, 0, freq_of(60.0), 0xf0);
        w(&mut d, 1000, 0xff17, 0x00);
        assert!(d
            .take(2000)
            .iter()
            .any(|t| t.dot == 1000 && t.event == Event::Off { ch: 1 }));
        play2(&mut d, 3000, freq_of(60.0), 0xf0);
        w(&mut d, 4000, 0xff26, 0x00);
        let ev = d.take(5000);
        assert!(ev.iter().any(|t| t.event == Event::Off { ch: 1 }));
        // Writes while the power is off do nothing.
        play2(&mut d, 6000, freq_of(60.0), 0xf0);
        assert!(ons(&d.take(7000)).is_empty());
    }

    #[test]
    fn what_cannot_be_placed_stays_the_chips() {
        // The sweep at work on channel 1.
        let mut d = decoder();
        w(&mut d, 0, 0xff10, 0x22);
        w(&mut d, 0, 0xff12, 0xf0);
        w(&mut d, 0, 0xff13, 0x00);
        w(&mut d, 0, 0xff14, 0x86);
        assert!(ons(&d.take(100)).is_empty());
        assert_eq!(d.mute() & 1, 0);
        // A channel the game says an effect holds.
        let mut d = decoder();
        play2(&mut d, 0, freq_of(60.0), 0xf0);
        assert_eq!(d.mute(), 0b0010);
        d.set_held(0b0010, 100);
        assert_eq!(d.mute(), 0);
        assert!(d.take(200).iter().any(|t| t.event == Event::Off { ch: 1 }));
        play2(&mut d, 300, freq_of(60.0), 0xf0);
        assert!(ons(&d.take(400)).is_empty());
        // A channel not converted.
        let mut regs = [0u8; 0x17];
        regs[0x16] = 0x80;
        let mut d = Decoder::new(0b0001, &regs, &[0; 16], true);
        play2(&mut d, 0, freq_of(60.0), 0xf0);
        assert!(ons(&d.take(100)).is_empty());
        assert_eq!(d.mute(), 0);
    }

    #[test]
    fn a_wave_rewritten_while_it_plays_is_the_chips() {
        let mut d = decoder();
        w(&mut d, 0, 0xff1a, 0x80);
        w(&mut d, 0, 0xff1c, 0x20);
        w(&mut d, 0, 0xff1d, freq_of(60.0) as u8);
        w(&mut d, 0, 0xff1e, 0x80 | (freq_of(60.0) >> 8) as u8);
        let ev = d.take(10);
        // The wave channel an octave below the squares at the same value.
        assert!((ons(&ev)[0] - 48.0).abs() < 0.05);
        assert_eq!(d.mute(), 0b0100);
        w(&mut d, 500, 0xff30, 0x12);
        assert_eq!(d.mute(), 0);
        assert!(d.take(600).iter().any(|t| t.event == Event::Off { ch: 2 }));
    }

    #[test]
    fn wave_shapes_and_noise_kinds() {
        let pack = |s: &dyn Fn(usize) -> u8| -> [u8; 16] {
            std::array::from_fn(|i| (s(2 * i) << 4) | s(2 * i + 1))
        };
        let square = pack(&|i| if i < 16 { 15 } else { 0 });
        let saw = pack(&|i| (i / 2) as u8);
        let sine =
            pack(&|i| (7.5 + 7.5 * (std::f32::consts::TAU * i as f32 / 32.0).sin()).round() as u8);
        assert_eq!(wave_shape(&square), WaveShape::Hollow);
        assert_eq!(wave_shape(&saw), WaveShape::Bright);
        assert_eq!(wave_shape(&sine), WaveShape::Soft);
        assert_ne!(wave_id(&square), wave_id(&saw));
        assert_eq!(noise_kind(0x00, 1).1, NoiseKind::Hat);
        assert_eq!(noise_kind(0x00, 0).1, NoiseKind::Cymbal);
        assert_eq!(noise_kind(0x41, 1).1, NoiseKind::Snare);
        assert_eq!(noise_kind(0x71, 1).1, NoiseKind::Kick);
    }

    #[test]
    fn panning_and_master_volume() {
        let mut d = decoder();
        w(&mut d, 10, 0xff25, 0xfd); // channel 2 left only
        w(&mut d, 20, 0xff24, 0x35);
        let ev = d.take(30);
        assert!(ev.contains(&Timed {
            dot: 10,
            event: Event::Pan {
                ch: 1,
                left: true,
                right: false
            }
        }));
        assert!(ev.contains(&Timed {
            dot: 20,
            event: Event::Master { left: 3, right: 5 }
        }));
    }
}
