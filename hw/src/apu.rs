// SPDX-License-Identifier: MIT
//! The sound unit: two square channels (the first with sweep), the wave channel and the noise
//! channel, the frame sequencer and the mixer.
//!
//! Driven lazily like the PPU: [`Apu::advance`] runs from one sample boundary to the next, and each
//! channel integrates its output over the stretch (its level times the dots it held it), so a
//! sample is the average of what the DACs put out during its period: a box filter that keeps high
//! notes from aliasing harshly, at a few steps per sample. A capacitor-like high-pass filter takes
//! the DC offset out, as on the hardware.

/// Output sample rate (stereo, interleaved `i16`).
pub const SAMPLE_RATE: u64 = 48_000;
const DOTS_PER_SECOND: u64 = 4_194_304;
/// The frame sequencer steps at 512 Hz.
const SEQ_DOTS: u64 = DOTS_PER_SECOND / 512;

use crate::music::{Decoder, RegWrite, Timed};

const DUTY: [u8; 4] = [0b0000_0001, 0b1000_0001, 0b1000_0111, 0b0111_1110];

#[derive(Debug, Clone, Default)]
struct Envelope {
    initial: u8,
    up: bool,
    period: u8,
    volume: u8,
    timer: u8,
}

impl Envelope {
    fn write(&mut self, v: u8) {
        self.initial = v >> 4;
        self.up = v & 8 != 0;
        self.period = v & 7;
    }

    fn trigger(&mut self) {
        self.volume = self.initial;
        self.timer = if self.period == 0 { 8 } else { self.period };
    }

    fn clock(&mut self) {
        if self.period == 0 {
            return;
        }
        self.timer = self.timer.saturating_sub(1);
        if self.timer == 0 {
            self.timer = self.period;
            if self.up && self.volume < 15 {
                self.volume += 1;
            } else if !self.up && self.volume > 0 {
                self.volume -= 1;
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Square {
    on: bool,
    dac: bool,
    duty: u8,
    pos: u8,
    freq: u16,
    /// Dots until the duty position advances.
    timer: u32,
    length: u16,
    length_on: bool,
    env: Envelope,
    // Sweep (channel 1 only).
    sweep_period: u8,
    sweep_down: bool,
    sweep_shift: u8,
    sweep_timer: u8,
    sweep_on: bool,
    shadow: u16,
}

impl Square {
    fn period(&self) -> u32 {
        (2048 - u32::from(self.freq)) * 4
    }

    fn level(&self) -> u8 {
        if self.on && (DUTY[self.duty as usize] >> (7 - self.pos)) & 1 != 0 {
            self.env.volume
        } else {
            0
        }
    }

    /// Runs `d` dots; returns the sum of the output level over them.
    fn run(&mut self, d: u32) -> u32 {
        let mut left = d;
        let mut sum = 0;
        while left > 0 {
            let step = left.min(self.timer.max(1));
            sum += u32::from(self.level()) * step;
            left -= step;
            self.timer = self.timer.saturating_sub(step);
            if self.timer == 0 {
                self.timer = self.period();
                self.pos = (self.pos + 1) & 7;
            }
        }
        sum
    }

    fn sweep_calc(&mut self) -> u16 {
        let delta = self.shadow >> self.sweep_shift;
        let f = if self.sweep_down {
            self.shadow.wrapping_sub(delta)
        } else {
            self.shadow + delta
        };
        if f > 2047 {
            self.on = false;
        }
        f
    }

    fn clock_sweep(&mut self) {
        self.sweep_timer = self.sweep_timer.saturating_sub(1);
        if self.sweep_timer == 0 {
            self.sweep_timer = if self.sweep_period == 0 {
                8
            } else {
                self.sweep_period
            };
            if self.sweep_on && self.sweep_period != 0 {
                let f = self.sweep_calc();
                if f <= 2047 && self.sweep_shift != 0 {
                    self.shadow = f;
                    self.freq = f;
                    self.sweep_calc();
                }
            }
        }
    }

    fn trigger(&mut self, with_sweep: bool) {
        self.on = self.dac;
        if self.length == 0 {
            self.length = 64;
        }
        self.timer = self.period();
        self.env.trigger();
        if with_sweep {
            self.shadow = self.freq;
            self.sweep_timer = if self.sweep_period == 0 {
                8
            } else {
                self.sweep_period
            };
            self.sweep_on = self.sweep_period != 0 || self.sweep_shift != 0;
            if self.sweep_shift != 0 {
                self.sweep_calc();
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Wave {
    on: bool,
    dac: bool,
    freq: u16,
    timer: u32,
    pos: u8,
    length: u16,
    length_on: bool,
    shift: u8,
    sample: u8,
}

impl Wave {
    fn period(&self) -> u32 {
        (2048 - u32::from(self.freq)) * 2
    }

    fn level(&self) -> u8 {
        if self.on && self.shift != 0 {
            self.sample >> (self.shift - 1)
        } else {
            0
        }
    }

    fn run(&mut self, d: u32, ram: &[u8; 16]) -> u32 {
        let mut left = d;
        let mut sum = 0;
        while left > 0 {
            let step = left.min(self.timer.max(1));
            sum += u32::from(self.level()) * step;
            left -= step;
            self.timer = self.timer.saturating_sub(step);
            if self.timer == 0 {
                self.timer = self.period();
                self.pos = (self.pos + 1) & 31;
                let b = ram[usize::from(self.pos / 2)];
                self.sample = if self.pos & 1 == 0 { b >> 4 } else { b & 15 };
            }
        }
        sum
    }

    fn trigger(&mut self) {
        self.on = self.dac;
        if self.length == 0 {
            self.length = 256;
        }
        self.timer = self.period() + 6;
        self.pos = 0;
    }
}

#[derive(Debug, Clone)]
struct Noise {
    on: bool,
    dac: bool,
    timer: u32,
    lfsr: u16,
    narrow: bool,
    shift: u8,
    divisor: u8,
    length: u16,
    length_on: bool,
    env: Envelope,
}

impl Default for Noise {
    fn default() -> Noise {
        Noise {
            on: false,
            dac: false,
            timer: 8,
            lfsr: 0x7fff,
            narrow: false,
            shift: 0,
            divisor: 0,
            length: 0,
            length_on: false,
            env: Envelope::default(),
        }
    }
}

impl Noise {
    fn period(&self) -> u32 {
        let d = if self.divisor == 0 {
            8
        } else {
            u32::from(self.divisor) * 16
        };
        d << self.shift
    }

    fn level(&self) -> u8 {
        if self.on && self.lfsr & 1 == 0 {
            self.env.volume
        } else {
            0
        }
    }

    fn run(&mut self, d: u32) -> u32 {
        let mut left = d;
        let mut sum = 0;
        while left > 0 {
            let step = left.min(self.timer.max(1));
            sum += u32::from(self.level()) * step;
            left -= step;
            self.timer = self.timer.saturating_sub(step);
            if self.timer == 0 {
                self.timer = self.period();
                let bit = (self.lfsr ^ (self.lfsr >> 1)) & 1;
                self.lfsr = (self.lfsr >> 1) | (bit << 14);
                if self.narrow {
                    self.lfsr = (self.lfsr & !0x40) | (bit << 6);
                }
            }
        }
        sum
    }

    fn trigger(&mut self) {
        self.on = self.dac;
        if self.length == 0 {
            self.length = 64;
        }
        self.timer = self.period();
        self.lfsr = 0x7fff;
        self.env.trigger();
    }
}

#[derive(Clone)]
pub struct Apu {
    /// NR10..NR52 as written (FF10..FF26), for reads.
    regs: [u8; 0x17],
    pub wave_ram: [u8; 16],
    power: bool,
    ch1: Square,
    ch2: Square,
    ch3: Wave,
    ch4: Noise,
    nr50: u8,
    nr51: u8,
    /// Dot the APU is caught up to.
    now: u64,
    seq_step: u8,
    next_seq: u64,
    /// Fraction of a sample period passed, in units of 1/SAMPLE_RATE dots.
    frac: u64,
    acc: [i64; 2],
    acc_dots: u64,
    cap: [f32; 2],
    out: Vec<i16>,
    /// Samples are only made while someone listens (`set_output`).
    output: bool,
    /// The register writes with their dots, while asked for ([`Apu::set_tap`]).
    tap: Option<Vec<RegWrite>>,
    /// The notes read from the writes, while asked for ([`Apu::set_music`]).
    music: Option<Box<Decoder>>,
    /// Channels left out of the mix (bit 0: channel 1): instruments play them instead.
    mute: u8,
}

impl Default for Apu {
    fn default() -> Apu {
        Apu {
            regs: [0; 0x17],
            wave_ram: [0; 16],
            power: true,
            ch1: Square::default(),
            ch2: Square::default(),
            ch3: Wave::default(),
            ch4: Noise::default(),
            nr50: 0x77,
            nr51: 0xf3,
            now: 0,
            seq_step: 0,
            next_seq: SEQ_DOTS,
            frac: 0,
            acc: [0; 2],
            acc_dots: 0,
            cap: [0.0; 2],
            out: Vec::with_capacity(4096),
            output: true,
            tap: None,
            music: None,
            mute: 0,
        }
    }
}

/// Bits that read as 1 for each register FF10..FF26 (write-only bits and unused ones).
const READ_OR: [u8; 0x17] = [
    0x80, 0x3f, 0x00, 0xff, 0xbf, 0xff, 0x3f, 0x00, 0xff, 0xbf, 0x7f, 0xff, 0x9f, 0xff, 0xbf, 0xff,
    0xff, 0x00, 0x00, 0xbf, 0x00, 0x00, 0x70,
];

impl Apu {
    /// Its state for a rewind: everything (the notes' decoder too) but the samples and register
    /// writes not taken yet.
    pub fn state(&self) -> Apu {
        let mut s = self.clone();
        s.out = Vec::new();
        s.tap = None;
        s
    }

    /// Back to a state [`Apu::state`] took; the samples and writes not taken yet, and whether
    /// samples are made, stay.
    pub fn set_state(&mut self, s: &Apu) {
        let out = std::mem::take(&mut self.out);
        let tap = self.tap.take();
        let output = self.output;
        *self = s.clone();
        self.out = out;
        self.tap = tap;
        self.output = output;
    }

    /// Whether samples are made (off for fast forward and headless runs).
    pub fn set_output(&mut self, on: bool) {
        self.output = on;
    }

    /// The dot the APU is caught up to.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Records every register write with its dot (FF10..FF26, wave RAM), for
    /// [`Apu::take_writes`]; nothing is kept while off (the default).
    pub fn set_tap(&mut self, on: bool) {
        self.tap = on.then(Vec::new);
    }

    /// The writes recorded since the last call.
    pub fn take_writes(&mut self) -> Vec<RegWrite> {
        self.tap.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Leaves channels out of the mix (bit 0: channel 1), whatever they play.
    pub fn set_mute(&mut self, mask: u8) {
        self.mute = mask & 15;
    }

    /// The channels left out of the mix.
    pub fn mute(&self) -> u8 {
        self.mute
    }

    /// Reads notes from the writes for the channels `convert` (bit 0: channel 1) and leaves out
    /// of the mix each channel while a note of it is played by instruments
    /// ([`crate::music`]); 0 stops (the chip plays everything again). The decoder starts from
    /// the registers as they are.
    pub fn set_music(&mut self, convert: u8) {
        let convert = convert & 15;
        if self.music.as_ref().map(|m| m.convert()) == Some(convert) {
            return;
        }
        self.music = (convert != 0).then(|| {
            Box::new(Decoder::new(
                convert,
                &self.regs,
                &self.wave_ram,
                self.power,
            ))
        });
        self.mute = 0;
    }

    /// The decoder, while notes are read.
    pub fn music_mut(&mut self) -> Option<&mut Decoder> {
        self.music.as_deref_mut()
    }

    /// The notes up to now (none while notes are not read).
    pub fn take_notes(&mut self) -> Vec<Timed> {
        let now = self.now;
        match &mut self.music {
            Some(m) => {
                let t = m.take(now);
                self.mute = m.mute();
                t
            }
            None => Vec::new(),
        }
    }

    /// A write for the tap and the decoder (only while one of them is on).
    #[cold]
    fn observe(&mut self, addr: u16, value: u8) {
        let w = RegWrite {
            dot: self.now,
            addr,
            value,
        };
        if let Some(t) = &mut self.tap {
            t.push(w);
        }
        if let Some(m) = &mut self.music {
            m.write(w);
            self.mute = m.mute();
        }
    }

    /// The samples made since the last call (interleaved stereo at [`SAMPLE_RATE`]).
    pub fn take_samples(&mut self) -> std::vec::Drain<'_, i16> {
        self.out.drain(..)
    }

    /// Runs to dot `to`.
    pub fn advance(&mut self, to: u64) {
        while self.now < to {
            let to_seq = self.next_seq - self.now;
            let to_sample = (DOTS_PER_SECOND - self.frac).div_ceil(SAMPLE_RATE);
            let d = (to - self.now).min(to_seq).min(to_sample).max(1);
            self.run(d as u32);
            self.now += d;
            self.frac += d * SAMPLE_RATE;
            if self.frac >= DOTS_PER_SECOND {
                self.frac -= DOTS_PER_SECOND;
                self.emit();
            }
            if self.now >= self.next_seq {
                self.next_seq += SEQ_DOTS;
                self.clock_sequencer();
            }
        }
    }

    /// DIV was reset at the current dot: the frame sequencer's next step comes a full period later,
    /// and if the bit it follows was set, it steps now (`bit_was_set`).
    pub fn div_reset(&mut self, bit_was_set: bool) {
        if bit_was_set {
            self.clock_sequencer();
        }
        self.next_seq = self.now + SEQ_DOTS;
    }

    fn run(&mut self, d: u32) {
        if !self.power {
            self.acc_dots += u64::from(d);
            return;
        }
        let levels = [
            (self.ch1.dac, self.ch1.run(d)),
            (self.ch2.dac, self.ch2.run(d)),
            (self.ch3.dac, self.ch3.run(d, &self.wave_ram)),
            (self.ch4.dac, self.ch4.run(d)),
        ];
        if !self.output {
            return;
        }
        for (i, (dac, sum)) in levels.into_iter().enumerate() {
            if !dac || self.mute & (1 << i) != 0 {
                continue;
            }
            // The DAC maps 0..15 to +1..-1 (in units of 1/15 here, times the dots).
            let analog = i64::from(d) * 15 - 2 * i64::from(sum);
            if self.nr51 & (1 << (i + 4)) != 0 {
                self.acc[0] += analog;
            }
            if self.nr51 & (1 << i) != 0 {
                self.acc[1] += analog;
            }
        }
        self.acc_dots += u64::from(d);
    }

    fn emit(&mut self) {
        if !self.output {
            self.acc = [0; 2];
            self.acc_dots = 0;
            return;
        }
        let dots = self.acc_dots.max(1) as f32;
        let vol = [
            f32::from(((self.nr50 >> 4) & 7) + 1),
            f32::from((self.nr50 & 7) + 1),
        ];
        for (side, v) in vol.iter().enumerate() {
            // Four channels at full swing and full volume reach 4 × 8 = 32 units of 1/15.
            let x = self.acc[side] as f32 / dots / 15.0 * v / 32.0;
            let y = x - self.cap[side];
            self.cap[side] = x - y * 0.996;
            self.out.push((y * 32767.0).clamp(-32768.0, 32767.0) as i16);
        }
        self.acc = [0; 2];
        self.acc_dots = 0;
    }

    fn clock_sequencer(&mut self) {
        let s = self.seq_step;
        self.seq_step = (s + 1) & 7;
        if !self.power {
            return;
        }
        if s & 1 == 0 {
            let len = |on: &mut bool, length: &mut u16, enabled: bool| {
                if enabled && *length > 0 {
                    *length -= 1;
                    if *length == 0 {
                        *on = false;
                    }
                }
            };
            len(&mut self.ch1.on, &mut self.ch1.length, self.ch1.length_on);
            len(&mut self.ch2.on, &mut self.ch2.length, self.ch2.length_on);
            len(&mut self.ch3.on, &mut self.ch3.length, self.ch3.length_on);
            len(&mut self.ch4.on, &mut self.ch4.length, self.ch4.length_on);
        }
        if s == 2 || s == 6 {
            self.ch1.clock_sweep();
        }
        if s == 7 {
            self.ch1.env.clock();
            self.ch2.env.clock();
            self.ch4.env.clock();
        }
    }

    /// Reads FF10..FF3F (caught up first).
    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0xff30..=0xff3f => self.wave_ram[usize::from(addr - 0xff30)],
            0xff26 => {
                let on = |b: bool, bit: u8| if b { 1 << bit } else { 0 };
                0x70 | on(self.power, 7)
                    | on(self.ch1.on, 0)
                    | on(self.ch2.on, 1)
                    | on(self.ch3.on, 2)
                    | on(self.ch4.on, 3)
            }
            0xff10..=0xff25 => {
                let i = usize::from(addr - 0xff10);
                self.regs[i] | READ_OR[i]
            }
            _ => 0xff,
        }
    }

    /// How loud channel `ch` (0..=3) is now, 0..=15: its envelope's volume, the wave channel's
    /// level; 0 while it is off.
    pub fn volume(&self, ch: usize) -> u8 {
        match ch {
            0 if self.ch1.on => self.ch1.env.volume,
            1 if self.ch2.on => self.ch2.env.volume,
            2 if self.ch3.on => [0, 15, 8, 4][usize::from(self.ch3.shift & 3)],
            3 if self.ch4.on => self.ch4.env.volume,
            _ => 0,
        }
    }

    /// PCM12 and PCM34 (CGB): the channels' current digital outputs.
    pub fn pcm12(&self) -> u8 {
        self.ch1.level() | (self.ch2.level() << 4)
    }

    pub fn pcm34(&self) -> u8 {
        self.ch3.level() | (self.ch4.level() << 4)
    }

    /// Writes FF10..FF3F (caught up first).
    pub fn write(&mut self, addr: u16, v: u8) {
        if self.tap.is_some() || self.music.is_some() {
            self.observe(addr, v);
        }
        if let 0xff30..=0xff3f = addr {
            self.wave_ram[usize::from(addr - 0xff30)] = v;
            return;
        }
        if addr == 0xff26 {
            let on = v & 0x80 != 0;
            if self.power && !on {
                for a in 0xff10..0xff26 {
                    self.write_reg(a, 0);
                }
                self.power = false;
            } else if !self.power && on {
                self.power = true;
                self.seq_step = 0;
            }
            return;
        }
        if !self.power || !(0xff10..0xff26).contains(&addr) {
            return;
        }
        self.write_reg(addr, v);
    }

    fn write_reg(&mut self, addr: u16, v: u8) {
        self.regs[usize::from(addr - 0xff10)] = v;
        let lo = |f: u16| (f & 0x700) | u16::from(v);
        let hi = |f: u16| (f & 0xff) | (u16::from(v & 7) << 8);
        match addr {
            0xff10 => {
                self.ch1.sweep_period = (v >> 4) & 7;
                self.ch1.sweep_down = v & 8 != 0;
                self.ch1.sweep_shift = v & 7;
            }
            0xff11 => {
                self.ch1.duty = v >> 6;
                self.ch1.length = 64 - u16::from(v & 0x3f);
            }
            0xff12 => {
                self.ch1.env.write(v);
                self.ch1.dac = v & 0xf8 != 0;
                self.ch1.on &= self.ch1.dac;
            }
            0xff13 => self.ch1.freq = lo(self.ch1.freq),
            0xff14 => {
                self.ch1.freq = hi(self.ch1.freq);
                self.ch1.length_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.ch1.trigger(true);
                }
            }
            0xff16 => {
                self.ch2.duty = v >> 6;
                self.ch2.length = 64 - u16::from(v & 0x3f);
            }
            0xff17 => {
                self.ch2.env.write(v);
                self.ch2.dac = v & 0xf8 != 0;
                self.ch2.on &= self.ch2.dac;
            }
            0xff18 => self.ch2.freq = lo(self.ch2.freq),
            0xff19 => {
                self.ch2.freq = hi(self.ch2.freq);
                self.ch2.length_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.ch2.trigger(false);
                }
            }
            0xff1a => {
                self.ch3.dac = v & 0x80 != 0;
                self.ch3.on &= self.ch3.dac;
            }
            0xff1b => self.ch3.length = 256 - u16::from(v),
            0xff1c => self.ch3.shift = (v >> 5) & 3,
            0xff1d => self.ch3.freq = lo(self.ch3.freq),
            0xff1e => {
                self.ch3.freq = hi(self.ch3.freq);
                self.ch3.length_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.ch3.trigger();
                }
            }
            0xff20 => self.ch4.length = 64 - u16::from(v & 0x3f),
            0xff21 => {
                self.ch4.env.write(v);
                self.ch4.dac = v & 0xf8 != 0;
                self.ch4.on &= self.ch4.dac;
            }
            0xff22 => {
                self.ch4.shift = v >> 4;
                self.ch4.narrow = v & 8 != 0;
                self.ch4.divisor = v & 7;
            }
            0xff23 => {
                self.ch4.length_on = v & 0x40 != 0;
                if v & 0x80 != 0 {
                    self.ch4.trigger();
                }
            }
            0xff24 => self.nr50 = v,
            0xff25 => self.nr51 = v,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_48000_stereo_samples_a_second() {
        let mut a = Apu::default();
        a.advance(DOTS_PER_SECOND);
        assert_eq!(a.take_samples().len(), 2 * SAMPLE_RATE as usize);
    }

    #[test]
    fn a_square_wave_is_heard_and_its_length_ends_it() {
        let mut a = Apu::default();
        a.write(0xff12, 0xf0); // full volume, DAC on
        a.write(0xff11, 0x80 | 0x3f); // 50 % duty, length 1
        a.write(0xff13, 0x00);
        a.write(0xff14, 0xc4); // trigger, length enabled
        assert_eq!(a.read(0xff26) & 1, 1);
        a.advance(SEQ_DOTS * 2);
        let peak = a.take_samples().map(|s| s.unsigned_abs()).max().unwrap();
        assert!(peak > 1000, "{peak}");
        assert_eq!(a.read(0xff26) & 1, 0);
    }

    /// Channel 2 at 50 %, full volume, triggered.
    fn square2(a: &mut Apu) {
        a.write(0xff17, 0xf0);
        a.write(0xff16, 0x80);
        a.write(0xff18, 0x00);
        a.write(0xff19, 0x86);
    }

    #[test]
    fn the_tap_records_writes_at_their_dot_and_leaves_the_samples_alone() {
        let mut plain = Apu::default();
        let mut tapped = Apu::default();
        tapped.set_tap(true);
        for a in [&mut plain, &mut tapped] {
            a.advance(1000);
            square2(a);
            a.advance(5000);
            a.write(0xff18, 0x40);
            a.advance(20_000);
        }
        let w = tapped.take_writes();
        assert_eq!(w.len(), 5);
        assert_eq!(
            w[0],
            RegWrite {
                dot: 1000,
                addr: 0xff17,
                value: 0xf0
            }
        );
        assert_eq!(w[4].dot, 5000);
        assert!(tapped.take_writes().is_empty());
        let (p, t): (Vec<i16>, Vec<i16>) = (
            plain.take_samples().collect(),
            tapped.take_samples().collect(),
        );
        assert_eq!(p, t);
        // Off: nothing kept.
        assert!(plain.take_writes().is_empty());
    }

    #[test]
    fn a_muted_channel_is_silent() {
        let mut a = Apu::default();
        a.set_mute(0b0010);
        square2(&mut a);
        a.advance(DOTS_PER_SECOND / 10);
        assert!(a.take_samples().all(|s| s == 0));
        a.set_mute(0);
        a.advance(DOTS_PER_SECOND / 5);
        assert!(a.take_samples().map(|s| s.unsigned_abs()).max().unwrap() > 1000);
    }

    #[test]
    fn notes_mute_the_channels_instruments_play() {
        let mut a = Apu::default();
        a.set_music(0b0011);
        square2(&mut a);
        assert_eq!(a.mute(), 0b0010);
        a.advance(DOTS_PER_SECOND / 10);
        let n = a.take_notes();
        assert!(matches!(n[0].event, crate::music::Event::On { ch: 1, .. }));
        assert!(a.take_samples().all(|s| s == 0));
        // Off again: the chip plays it all.
        a.set_music(0);
        assert_eq!(a.mute(), 0);
        assert!(a.take_notes().is_empty());
    }
}
