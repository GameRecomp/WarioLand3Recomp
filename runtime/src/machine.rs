// SPDX-License-Identifier: MIT
//! The machine: CPU state, bus and host together, the event service and the run loop.

use crate::bus::Bus;
use crate::interp;
use crate::trace::{self, Trace};
use rc_abi::Cpu;
use rc_platform::{Host, Input};

/// What the machine reports to the program around it.
pub trait Battery {
    /// The cartridge RAM saved last time, if any.
    fn load(&mut self) -> Option<Vec<u8>>;
    /// The cartridge RAM to keep.
    fn save(&mut self, data: &[u8]);
}

/// No saving (tests, benchmarks).
pub struct NoBattery;

impl Battery for NoBattery {
    fn load(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn save(&mut self, _: &[u8]) {}
}

pub struct Machine {
    pub cpu: Cpu,
    pub bus: Box<Bus>,
    host: Box<dyn Host>,
    battery: Box<dyn Battery>,
    /// Frames shown so far.
    pub frames: u64,
    /// The host asked to stop.
    pub quit: bool,
    input: Input,
    /// Frames since cartridge RAM was last written to the battery.
    since_save: u32,
    /// `RC_TRACE=pc`: how often each (bank, address) began an instruction.
    pub pc_counts: Option<std::collections::HashMap<(u16, u16), u64>>,
    /// `RC_TRACE=code`: what ran, for the discovery.
    pub trace: Option<Box<Trace>>,
    /// `RC_FRAMEHASH`: each frame's picture hash.
    pub frame_hashes: Option<Vec<u64>>,
}

/// FNV-1a over a picture's pixels: frames compared between runs (lifted and interpreted).
pub fn picture_hash(picture: &[u32]) -> u64 {
    picture.iter().fold(0xcbf2_9ce4_8422_2325, |h, &p| {
        (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3)
    })
}

impl Machine {
    /// A Color Game Boy with `rom` inserted, as the boot ROM leaves it.
    pub fn new(
        rom: &[u8],
        ram_size: usize,
        host: Box<dyn Host>,
        mut battery: Box<dyn Battery>,
    ) -> Machine {
        let mut bus = Box::new(Bus::new(rom, ram_size));
        if let Some(saved) = battery.load() {
            bus.load_sram(&saved);
        }
        let mut cpu = Cpu::after_boot_cgb();
        bus.map(&mut cpu);
        bus.set_deadline(&mut cpu);
        Machine {
            cpu,
            bus,
            host,
            battery,
            frames: 0,
            quit: false,
            input: Input::default(),
            since_save: 0,
            pc_counts: None,
            trace: None,
            frame_hashes: None,
        }
    }

    /// The deadline passed: catch the hardware up, and hand a finished picture to the host.
    pub fn service(&mut self) {
        self.bus.catch_up(&mut self.cpu);
        if self.bus.frame_ready {
            self.bus.frame_ready = false;
            self.frame();
            self.bus.set_deadline(&mut self.cpu);
        }
    }

    fn frame(&mut self) {
        self.frames += 1;
        self.bus.catch_up_audio(&self.cpu);
        let samples: Vec<i16> = self.bus.apu.take_samples().collect();
        if !self.input.fast_forward {
            self.host.audio(&samples);
        }
        if let Some(h) = &mut self.frame_hashes {
            h.push(picture_hash(&self.bus.ppu.picture[..]));
        }
        self.input = self.host.frame(&self.bus.ppu.picture);
        self.bus.set_buttons(self.input.buttons);
        self.bus.apu.set_output(!self.input.fast_forward);
        if self.input.quit {
            self.quit = true;
        }
        // Save when the game closes cartridge RAM after writing it, or a second after the last
        // write if it never does, and when the program stops.
        self.since_save += 1;
        if self.bus.sram_dirty && (self.bus.save_due || self.since_save > 60 || self.quit) {
            self.save();
        }
    }

    pub fn save(&mut self) {
        self.battery.save(self.bus.sram());
        self.bus.sram_dirty = false;
        self.bus.save_due = false;
        self.since_save = 0;
    }

    /// Interprets until the host asks to stop.
    pub fn run_interpreted(&mut self) {
        while !self.quit {
            self.run_interpreted_for(u64::MAX);
        }
    }

    /// Interprets until `frames` frames were shown (or the host asks to stop).
    pub fn run_interpreted_for(&mut self, frames: u64) {
        let target = self.frames.saturating_add(frames);
        while !self.quit && self.frames < target {
            if self.cpu.cycles >= self.cpu.deadline {
                self.service();
                continue;
            }
            let pc_before = self.cpu.pc;
            if interp::interrupt(&mut self.cpu, &mut self.bus) {
                if let Some(t) = &mut self.trace {
                    t.interrupt(self.cpu.pc, pc_before, self.cpu.sp);
                }
            }
            if let Some(t) = &mut self.trace {
                let pc = self.cpu.pc;
                let from = trace::loc(&self.cpu, &self.bus, pc);
                let op = self.bus.peek(pc);
                let len = u16::from(rc_sm83::decode(pc, &[op, 0, 0]).len);
                let k = trace::kind(op);
                let halted = self.bus.halted;
                let sp = self.cpu.sp;
                interp::step(&mut self.cpu, &mut self.bus);
                if !halted {
                    t.before(from);
                    t.after(&self.cpu, &self.bus, from, k, len, sp);
                }
                continue;
            }
            if let Some(counts) = &mut self.pc_counts {
                let pc = self.cpu.pc;
                let bank = if (0x4000..0x8000).contains(&pc) {
                    self.cpu.rom_bank
                } else {
                    0
                };
                *counts.entry((bank, pc)).or_default() += 1;
            }
            interp::step(&mut self.cpu, &mut self.bus);
        }
    }
}

impl Machine {
    /// The most executed (bank, address) pairs, most first.
    pub fn hottest(&self, n: usize) -> Vec<((u16, u16), u64)> {
        let mut v: Vec<_> = self
            .pc_counts
            .iter()
            .flatten()
            .map(|(&k, &c)| (k, c))
            .collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
}
