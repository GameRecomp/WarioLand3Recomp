// SPDX-License-Identifier: MIT
//! The machine: CPU state, bus and host together, the event service and the run loop.

use crate::bus::Bus;
use crate::interp;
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
            interp::interrupt(&mut self.cpu, &mut self.bus);
            interp::step(&mut self.cpu, &mut self.bus);
        }
    }
}
