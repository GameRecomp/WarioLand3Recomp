// SPDX-License-Identifier: MIT
//! The memory map: ROM and its MBC5, VRAM and WRAM banks, cartridge RAM, OAM, I/O, HRAM and IE,
//! OAM DMA and HDMA, the joypad and the serial port; the hardware units and the clock.
//!
//! All memory the CPU can address directly lives in one allocation that is only ever reached
//! through raw pointers (the page tables in [`Cpu`] point into it), so lifted code, the
//! interpreter and the bus can all access it without references that alias.
//!
//! Invariant: every hardware unit is caught up to its last event at or before `cpu.cycles`, and
//! `cpu.deadline` is the machine cycle of the next one. Between two events nothing the CPU does
//! to plain memory can change what the hardware already produced, so VRAM and WRAM are written
//! directly; only I/O goes through here.

use crate::clock::Clock;
use rc_abi::Cpu;
use rc_hw::apu::Apu;
use rc_hw::ppu::{Ppu, Vram};
use rc_hw::timer::Timer;

const VRAM_SIZE: usize = 0x4000;
const WRAM_SIZE: usize = 0x8000;

/// Interrupt bits.
pub const IRQ_TIMER: u8 = 4;
pub const IRQ_SERIAL: u8 = 8;
pub const IRQ_JOYPAD: u8 = 16;

pub struct Bus {
    mem: *mut u8,
    mem_len: usize,
    rom_len: usize,
    vram_off: usize,
    wram_off: usize,
    sram_off: usize,
    sram_len: usize,
    rom_banks: usize,

    // MBC5.
    rom_bank: u16,
    ram_bank: u8,
    ram_enabled: bool,
    /// Cartridge RAM written since the last save.
    pub sram_dirty: bool,
    /// The game disabled cartridge RAM after writing it: a good moment to save.
    pub save_due: bool,

    vbk: u8,
    svbk: u8,
    /// The VRAM pages are left out of the page tables (the PPU holds VRAM: mode 3).
    vram_unmapped: bool,
    pub ie: u8,
    pub iflag: u8,
    hram: [u8; 127],
    p1_select: u8,
    /// Held buttons as the platform reports them (`rc_platform::button` bits).
    buttons: u8,
    sb: u8,
    sc: u8,
    serial_end: Option<u64>,
    /// Bytes the game sent over the link cable (the test ROMs report there).
    pub serial_out: Vec<u8>,
    key1: u8,
    rp: u8,
    undoc: [u8; 4],
    dma: u8,
    /// OAM DMA's transfer: the CPU's OAM accesses at cycles in `dma_from < c <= dma_to` see 0xFF
    /// and change nothing (the bytes themselves are copied at once).
    dma_from: u64,
    dma_to: u64,
    hdma_src: u16,
    hdma_dst: u16,
    /// Blocks of 16 bytes left in an HBlank HDMA, minus one; `None` when idle.
    hdma_left: Option<u8>,

    pub clock: Clock,
    pub ppu: Ppu,
    pub apu: Apu,
    pub timer: Timer,
    /// The PPU finished a picture since the machine last looked.
    pub frame_ready: bool,
    /// The CPU is halted (stopped, until an interrupt is pending).
    pub halted: bool,
    pub halt_bug: bool,
    /// `RC_PROFILE`: where the time goes.
    pub profile: Option<Box<Profile>>,
    /// Calls into a ROM bank the game module wants to know of (its rumble: the game's sound
    /// effects), set by the machine from [`crate::Surroundings::calls_to_watch`].
    pub call_watch: Option<CallWatch>,
}

/// Calls to watch: those that map ROM bank `bank` (through the MBC, as a bank-0 trampoline
/// does) with the stack as one of `calls` says: words (offset from SP in bytes, value), the
/// return addresses that tell the call. The MBC write goes through the runtime in every back end
/// (the interpreter, lifted Rust, native code, WebAssembly), with the registers and the stack in
/// their places, so the calls are seen whatever runs the game.
#[derive(Debug, Clone, Default)]
pub struct CallWatch {
    pub bank: u8,
    pub calls: Vec<Vec<(u16, u16)>>,
    /// Seen since the machine last took them (once a frame).
    pub seen: Vec<WatchedCall>,
}

impl CallWatch {
    /// More in a frame are dropped.
    pub const MOST: usize = 64;
}

/// A call [`CallWatch`] saw: which of its `calls`, and the registers as the bank was mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchedCall {
    pub call: usize,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
}

/// Time spent per part (`RC_PROFILE`).
#[derive(Debug, Default, Clone)]
pub struct Profile {
    pub ppu: std::time::Duration,
    pub apu: std::time::Duration,
    pub host: std::time::Duration,
    pub catch_ups: u64,
}

rc_hw::state_of! {
    /// The bus's own registers, for a rewind ([`BusState`]).
    struct BusRegs of Bus {
        rom_bank: u16,
        ram_bank: u8,
        ram_enabled: bool,
        vbk: u8,
        svbk: u8,
        vram_unmapped: bool,
        ie: u8,
        iflag: u8,
        hram: [u8; 127],
        p1_select: u8,
        buttons: u8,
        sb: u8,
        sc: u8,
        serial_end: Option<u64>,
        key1: u8,
        rp: u8,
        undoc: [u8; 4],
        dma: u8,
        dma_from: u64,
        dma_to: u64,
        hdma_src: u16,
        hdma_dst: u16,
        hdma_left: Option<u8>,
        frame_ready: bool,
        halted: bool,
        halt_bug: bool,
        clock: Clock,
        timer: Timer,
    }
}

/// The machine's state besides the CPU's and the memory's ([`Bus::ram`]), for a rewind
/// (`crate::rewind`): the bus's registers, the PPU's and the APU's.
#[derive(Clone)]
pub struct BusState {
    regs: BusRegs,
    ppu: rc_hw::ppu::PpuState,
    apu: Apu,
}

impl Drop for Bus {
    fn drop(&mut self) {
        // SAFETY: `mem` came from `Box::into_raw` of a boxed slice of `mem_len` bytes in `new` and
        // is freed exactly once, here.
        unsafe {
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                self.mem,
                self.mem_len,
            )));
        }
    }
}

impl Bus {
    /// A bus for `rom` with `ram_size` bytes of cartridge RAM.
    pub fn new(rom: &[u8], ram_size: usize) -> Bus {
        let rom_len = rom.len().max(0x8000).next_power_of_two();
        let sram_len = ram_size.max(0x2000);
        let vram_off = rom_len;
        let wram_off = vram_off + VRAM_SIZE;
        let sram_off = wram_off + WRAM_SIZE;
        let mem_len = sram_off + sram_len;
        let mut v = vec![0u8; mem_len];
        v[..rom.len()].copy_from_slice(rom);
        // Unwritten cartridge RAM reads as 0xFF.
        v[sram_off..].fill(0xff);
        let mem = Box::into_raw(v.into_boxed_slice()).cast::<u8>();
        Bus {
            mem,
            mem_len,
            rom_len,
            vram_off,
            vram_unmapped: false,
            wram_off,
            sram_off,
            sram_len: if ram_size == 0 { 0 } else { sram_len },
            rom_banks: rom_len / 0x4000,
            rom_bank: 1,
            ram_bank: 0,
            ram_enabled: false,
            sram_dirty: false,
            save_due: false,
            vbk: 0,
            svbk: 1,
            ie: 0,
            iflag: 0xe1,
            hram: [0; 127],
            p1_select: 0x30,
            buttons: 0,
            sb: 0,
            sc: 0x7e,
            serial_end: None,
            serial_out: Vec::new(),
            key1: 0,
            rp: 0,
            undoc: [0; 4],
            dma: 0xff,
            dma_from: 0,
            dma_to: 0,
            hdma_src: 0,
            hdma_dst: 0x8000,
            hdma_left: None,
            clock: Clock::default(),
            ppu: Ppu::default(),
            apu: Apu::default(),
            timer: Timer::default(),
            frame_ready: false,
            halted: false,
            halt_bug: false,
            profile: None,
            call_watch: None,
        }
    }

    fn ptr(&self, off: usize) -> *mut u8 {
        debug_assert!(off < self.mem_len);
        // SAFETY: `off` is inside the allocation of `mem_len` bytes.
        unsafe { self.mem.add(off) }
    }

    fn vram(&self) -> &Vram {
        // SAFETY: VRAM is 0x4000 bytes inside the allocation; nothing writes it during the borrow
        // (the bus is borrowed mutably by the caller, and the CPU is not running).
        unsafe { &*(self.ptr(self.vram_off) as *const Vram) }
    }

    /// Both VRAM banks (0x8000.. of bank 0, then of bank 1), for tools and research.
    pub fn vram_banks(&self) -> &Vram {
        self.vram()
    }

    /// All eight WRAM banks of 4 KiB (bank 0 is 0xC000.., bank n of 0xD000.. at n × 4 KiB), for
    /// tools and research.
    pub fn wram_banks(&self) -> &[u8] {
        // SAFETY: WRAM is 0x8000 bytes inside the allocation.
        unsafe { std::slice::from_raw_parts(self.ptr(self.wram_off), 0x8000) }
    }

    /// The cartridge's ROM, every bank (for game modules that read the game's tables).
    pub fn rom(&self) -> &[u8] {
        // SAFETY: the ROM is the first `rom_len` bytes of the allocation.
        unsafe { std::slice::from_raw_parts(self.ptr(0), self.rom_len) }
    }

    /// WRAM's eight banks and the cartridge RAM, to change (game modules, between frames).
    pub fn wram_and_sram_mut(&mut self) -> (&mut [u8], &mut [u8]) {
        // SAFETY: WRAM and cartridge RAM are separate parts of the allocation, and `&mut self`
        // keeps every other access out while they are borrowed.
        unsafe {
            (
                std::slice::from_raw_parts_mut(self.ptr(self.wram_off), 0x8000),
                std::slice::from_raw_parts_mut(self.ptr(self.sram_off), self.sram_len),
            )
        }
    }

    /// VRAM, WRAM and the cartridge RAM in one: the memory a rewind keeps besides
    /// [`Bus::state`] (OAM, HRAM and the units' registers are there).
    pub fn ram(&self) -> &[u8] {
        // SAFETY: VRAM, WRAM and cartridge RAM follow each other up to the allocation's end.
        unsafe { std::slice::from_raw_parts(self.ptr(self.vram_off), self.mem_len - self.vram_off) }
    }

    /// Everything but the memory, for a rewind.
    pub fn state(&self) -> BusState {
        BusState {
            regs: BusRegs::save(self),
            ppu: self.ppu.state(),
            apu: self.apu.state(),
        }
    }

    /// Back to a [`Bus::state`] and [`Bus::ram`] taken together; the CPU's page tables are the
    /// caller's to point again ([`Bus::map`]). Whether the cartridge RAM waits to be saved stays.
    pub fn set_state(&mut self, s: &BusState, ram: &[u8]) {
        s.regs.load(self);
        self.ppu.set_state(&s.ppu);
        self.apu.set_state(&s.apu);
        let n = ram.len().min(self.mem_len - self.vram_off);
        // SAFETY: at most the bytes from VRAM to the allocation's end.
        unsafe { std::ptr::copy_nonoverlapping(ram.as_ptr(), self.ptr(self.vram_off), n) };
    }

    /// The battery-backed cartridge RAM.
    pub fn sram(&self) -> &[u8] {
        // SAFETY: as `vram`.
        unsafe { std::slice::from_raw_parts(self.ptr(self.sram_off), self.sram_len) }
    }

    pub fn load_sram(&mut self, data: &[u8]) {
        let n = data.len().min(self.sram_len);
        // SAFETY: at most `sram_len` bytes into the cartridge RAM's part of the allocation.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), self.ptr(self.sram_off), n) };
    }

    fn rom_off(&self, bank: usize) -> usize {
        (bank % self.rom_banks) * 0x4000
    }

    fn sram_bank_off(&self) -> Option<usize> {
        if !self.ram_enabled || self.sram_len == 0 {
            return None;
        }
        let banks = (self.sram_len / 0x2000).max(1);
        Some(self.sram_off + (usize::from(self.ram_bank) % banks) * 0x2000)
    }

    /// Points the page tables at the memory mapped now.
    pub fn map(&self, cpu: &mut Cpu) {
        let romx = self.rom_off(usize::from(self.rom_bank));
        let wram_n = usize::from(self.svbk & 7).max(1);
        let wramx = self.wram_off + wram_n * 0x1000;
        let sram = self.sram_bank_off();
        for i in 0..16 {
            let (r, w): (Option<usize>, Option<usize>) = match i {
                0..=3 => (Some(i * 0x1000), None),
                4..=7 => (Some(romx + (i - 4) * 0x1000), None),
                // While the PPU draws (mode 3) VRAM goes through the bus, which refuses it; the
                // pages come and go with the mode, whose changes are events.
                8 | 9 if self.vram_unmapped => (None, None),
                8 | 9 => {
                    let o = self.vram_off + usize::from(self.vbk & 1) * 0x2000 + (i - 8) * 0x1000;
                    (Some(o), Some(o))
                }
                // Cartridge RAM writes go through the bus, which notes them for saving.
                10 | 11 => (sram.map(|s| s + (i - 10) * 0x1000), None),
                12 | 14 => (Some(self.wram_off), Some(self.wram_off)),
                13 => (Some(wramx), Some(wramx)),
                _ => (None, None),
            };
            cpu.read_page[i] = r.map_or(std::ptr::null(), |o| self.ptr(o) as *const u8);
            cpu.write_page[i] = w.map_or(std::ptr::null_mut(), |o| self.ptr(o));
        }
        cpu.rom_bank = self.rom_bank;
    }

    /// Whether the CPU's OAM access in this cycle is shut out: by OAM DMA, or by the PPU reading
    /// OAM (modes 2 and 3).
    fn oam_locked(&mut self, cpu: &mut Cpu) -> bool {
        if self.oam_dma_busy(cpu.cycles) {
            return true;
        }
        self.sync(cpu);
        self.ppu.oam_locked()
    }

    /// Whether the PPU holds VRAM in this cycle (mode 3).
    fn vram_locked(&mut self, cpu: &mut Cpu) -> bool {
        self.sync(cpu);
        self.ppu.vram_locked()
    }

    /// Whether OAM DMA holds OAM at cycle `c`.
    fn oam_dma_busy(&self, c: u64) -> bool {
        self.dma_from < c && c <= self.dma_to
    }

    /// A byte of memory as the CPU would read it, without side effects (DMA sources, debugging;
    /// I/O reads as 0xFF except HRAM and IE).
    pub fn peek(&self, a: u16) -> u8 {
        match a {
            0xfe00..=0xfe9f => return self.ppu.oam[usize::from(a - 0xfe00)],
            0xff80..=0xfffe => return self.hram[usize::from(a - 0xff80)],
            0xffff => return self.ie,
            _ => {}
        }
        let a_ = usize::from(a);
        // SAFETY: every offset below is inside its region of the allocation.
        unsafe {
            match a {
                0x0000..=0x3fff => *self.ptr(a_),
                0x4000..=0x7fff => {
                    *self.ptr(self.rom_off(usize::from(self.rom_bank)) + a_ - 0x4000)
                }
                0x8000..=0x9fff => {
                    *self.ptr(self.vram_off + usize::from(self.vbk & 1) * 0x2000 + a_ - 0x8000)
                }
                0xa000..=0xbfff => match self.sram_bank_off() {
                    Some(o) => *self.ptr(o + a_ - 0xa000),
                    None => 0xff,
                },
                0xc000..=0xcfff | 0xe000..=0xefff => *self.ptr(self.wram_off + (a_ & 0xfff)),
                0xd000..=0xdfff | 0xf000..=0xfdff => {
                    let n = usize::from(self.svbk & 7).max(1);
                    *self.ptr(self.wram_off + n * 0x1000 + (a_ & 0xfff))
                }
                _ => 0xff,
            }
        }
    }

    // ---- the clock and the hardware ----

    /// Catches every unit up to `cpu.cycles`, raises their interrupts, performs HBlank HDMA, and
    /// sets `cpu.deadline` to the next event.
    pub fn catch_up(&mut self, cpu: &mut Cpu) {
        let cycles = cpu.cycles;
        if self.timer.advance(cycles * 4) {
            self.iflag |= IRQ_TIMER;
        }
        if let Some(end) = self.serial_end {
            if cycles >= end {
                self.serial_end = None;
                self.sb = 0xff;
                self.sc &= 0x7f;
                self.iflag |= IRQ_SERIAL;
            }
        }
        let dots = self.clock.dots(cycles);
        let vram: *const Vram = self.vram();
        // SAFETY: the PPU reads VRAM while the bus updates only its own fields.
        let t0 = self.profile.as_ref().map(|_| std::time::Instant::now());
        let ev = self.ppu.advance(dots, unsafe { &*vram });
        if let (Some(p), Some(t0)) = (&mut self.profile, t0) {
            p.ppu += t0.elapsed();
            p.catch_ups += 1;
        }
        self.iflag |= ev.irq;
        if ev.frame {
            self.frame_ready = true;
        }
        for _ in 0..ev.hblanks {
            if self.hdma_left.is_some() {
                self.hdma_block(cpu);
            }
        }
        self.remap_vram(cpu);
        self.set_deadline(cpu);
    }

    /// Takes the VRAM pages out of the page tables while the PPU holds VRAM, and back after.
    fn remap_vram(&mut self, cpu: &mut Cpu) {
        let locked = self.ppu.vram_locked();
        if locked != self.vram_unmapped {
            self.vram_unmapped = locked;
            for i in 8..10 {
                if locked {
                    cpu.read_page[i] = std::ptr::null();
                    cpu.write_page[i] = std::ptr::null_mut();
                } else {
                    let o = self.vram_off + usize::from(self.vbk & 1) * 0x2000 + (i - 8) * 0x1000;
                    cpu.read_page[i] = self.ptr(o) as *const u8;
                    cpu.write_page[i] = self.ptr(o);
                }
            }
        }
    }

    /// The next event: the PPU's next mode change, the timer's overflow, the end of a serial
    /// transfer. Forced to now when a picture waits.
    pub fn set_deadline(&mut self, cpu: &mut Cpu) {
        if self.frame_ready {
            cpu.deadline = 0;
            return;
        }
        let mut d = self.clock.cycles_at(self.ppu.next_event());
        if let Some(t) = self.timer.next_irq() {
            d = d.min(t.div_ceil(4));
        }
        if let Some(e) = self.serial_end {
            d = d.min(e);
        }
        cpu.deadline = d.max(cpu.cycles + 1);
        // An interrupt that can be taken, or `ei` about to take effect: the service runs at the
        // next instruction boundary.
        if (cpu.ime != 0 && self.ie & self.iflag & 0x1f != 0) || cpu.ime_delay != 0 {
            cpu.deadline = cpu.cycles;
        }
    }

    /// The APU's samples are made up to now (the machine calls this once a frame).
    pub fn catch_up_audio(&mut self, cpu: &Cpu) {
        let t0 = self.profile.as_ref().map(|_| std::time::Instant::now());
        self.apu.advance(self.clock.dots(cpu.cycles));
        if let (Some(p), Some(t0)) = (&mut self.profile, t0) {
            p.apu += t0.elapsed();
        }
    }

    // ---- input ----

    /// The platform's buttons; newly pressed ones visible to the selected lines raise the joypad
    /// interrupt.
    pub fn set_buttons(&mut self, buttons: u8) {
        let before = self.p1_low();
        self.buttons = buttons;
        if before & !self.p1_low() & 0x0f != 0 {
            self.iflag |= IRQ_JOYPAD;
        }
    }

    fn p1_low(&self) -> u8 {
        let mut pressed = 0;
        if self.p1_select & 0x10 == 0 {
            pressed |= self.buttons & 0x0f;
        }
        if self.p1_select & 0x20 == 0 {
            pressed |= self.buttons >> 4;
        }
        !pressed & 0x0f
    }

    // ---- slow paths ----

    /// A read the page tables do not serve.
    ///
    /// An access happens at the start of its machine cycle, `cpu.cycles` already counting that
    /// cycle: the hardware is seen as it was one cycle earlier, while interrupts are taken at the
    /// end of the instruction (mooneye's PPU and timer timing tests tell the two apart).
    pub fn read_slow(&mut self, cpu: &mut Cpu, a: u16) -> u8 {
        cpu.cycles -= 1;
        let v = self.read_slow_at(cpu, a);
        cpu.cycles += 1;
        v
    }

    fn read_slow_at(&mut self, cpu: &mut Cpu, a: u16) -> u8 {
        match a {
            0xa000..=0xbfff => self.peek(a),
            0xf000..=0xfdff => self.peek(a),
            0x8000..=0x9fff if self.vram_locked(cpu) => 0xff,
            0x8000..=0x9fff => self.peek(a),
            0xfe00..=0xfe9f if self.oam_locked(cpu) => 0xff,
            0xfe00..=0xfe9f => self.ppu.oam[usize::from(a - 0xfe00)],
            0xfea0..=0xfeff => 0,
            0xff80..=0xfffe => self.hram[usize::from(a - 0xff80)],
            0xffff => self.ie,
            0xff00..=0xff7f => self.read_io(cpu, a),
            // Pages the tables always serve; reached only if they are not set up.
            _ => self.peek(a),
        }
    }

    /// A write the page tables do not serve.
    /// At the start of its machine cycle, as [`Bus::read_slow`].
    pub fn write_slow(&mut self, cpu: &mut Cpu, a: u16, v: u8) {
        cpu.cycles -= 1;
        self.write_slow_at(cpu, a, v);
        cpu.cycles += 1;
    }

    /// A call [`Bus::call_watch`] waits for: the ROM bank it maps, the stack as the bank is
    /// written.
    fn watch_bank(&mut self, cpu: &Cpu, v: u8) {
        let Some(w) = self.call_watch.as_ref().filter(|w| w.bank == v) else {
            return;
        };
        let word = |at: u16| {
            let a = cpu.sp.wrapping_add(at);
            u16::from(self.peek(a)) | (u16::from(self.peek(a.wrapping_add(1))) << 8)
        };
        let Some(call) = w
            .calls
            .iter()
            .position(|c| c.iter().all(|&(at, value)| word(at) == value))
        else {
            return;
        };
        let Some(w) = self.call_watch.as_mut() else {
            return;
        };
        if w.seen.len() < CallWatch::MOST {
            w.seen.push(WatchedCall {
                call,
                bc: u16::from_be_bytes([cpu.b, cpu.c]),
                de: u16::from_be_bytes([cpu.d, cpu.e]),
                hl: u16::from_be_bytes([cpu.h, cpu.l]),
            });
        }
    }

    fn write_slow_at(&mut self, cpu: &mut Cpu, a: u16, v: u8) {
        match a {
            0x0000..=0x1fff => {
                let on = v & 0x0f == 0x0a;
                if self.ram_enabled && !on && self.sram_dirty {
                    self.save_due = true;
                }
                self.ram_enabled = on;
                self.map(cpu);
            }
            0x2000..=0x2fff => {
                self.watch_bank(cpu, v);
                self.rom_bank = (self.rom_bank & 0x100) | u16::from(v);
                self.map(cpu);
            }
            0x3000..=0x3fff => {
                self.rom_bank = (self.rom_bank & 0xff) | (u16::from(v & 1) << 8);
                self.map(cpu);
            }
            0x4000..=0x5fff => {
                self.ram_bank = v & 0x0f;
                self.map(cpu);
            }
            0x6000..=0x7fff => {}
            0xa000..=0xbfff => {
                if let Some(o) = self.sram_bank_off() {
                    // SAFETY: inside the selected 8 KiB bank of cartridge RAM.
                    unsafe { *self.ptr(o + usize::from(a - 0xa000)) = v };
                    self.sram_dirty = true;
                }
            }
            0xf000..=0xfdff => {
                let n = usize::from(self.svbk & 7).max(1);
                // SAFETY: inside WRAM bank n.
                unsafe { *self.ptr(self.wram_off + n * 0x1000 + usize::from(a & 0xfff)) = v };
            }
            0x8000..=0x9fff if self.vram_locked(cpu) => {}
            0x8000..=0x9fff => {
                let o =
                    self.vram_off + usize::from(self.vbk & 1) * 0x2000 + usize::from(a - 0x8000);
                // SAFETY: inside the selected 8 KiB bank of VRAM.
                unsafe { *self.ptr(o) = v };
            }
            0xfe00..=0xfe9f if self.oam_locked(cpu) => {}
            0xfe00..=0xfe9f => self.ppu.oam[usize::from(a - 0xfe00)] = v,
            0xfea0..=0xfeff => {}
            0xff80..=0xfffe => self.hram[usize::from(a - 0xff80)] = v,
            0xffff => {
                self.ie = v;
                self.set_deadline(cpu);
            }
            0xff00..=0xff7f => self.write_io(cpu, a, v),
            // VRAM and WRAM pages the tables always serve.
            _ => {
                let p = cpu.write_page[usize::from(a >> 12)];
                if !p.is_null() {
                    // SAFETY: a mapped page of 4 KiB.
                    unsafe { *p.add(usize::from(a & 0xfff)) = v };
                }
            }
        }
    }

    /// Before an I/O access: the full catch-up only when an event fell due inside the instruction
    /// (otherwise every unit is caught up to its last event already, the invariant above); the
    /// timer always, since DIV and TIMA count between events.
    fn sync(&mut self, cpu: &mut Cpu) {
        if cpu.cycles >= cpu.deadline {
            self.catch_up(cpu);
        } else if self.timer.advance(cpu.cycles * 4) {
            self.iflag |= IRQ_TIMER;
        }
    }

    fn read_io(&mut self, cpu: &mut Cpu, a: u16) -> u8 {
        self.sync(cpu);
        match a {
            0xff00 => 0xc0 | self.p1_select | self.p1_low(),
            0xff01 => self.sb,
            0xff02 => self.sc | 0x7c,
            0xff04 => self.timer.div(),
            0xff05 => self.timer.tima,
            0xff06 => self.timer.tma,
            0xff07 => self.timer.tac | 0xf8,
            0xff0f => self.iflag | 0xe0,
            0xff10..=0xff3f => {
                self.catch_up_audio(cpu);
                self.apu.read(a)
            }
            0xff40 => self.ppu.lcdc,
            0xff41 => self.ppu.stat(),
            0xff42 => self.ppu.scy,
            0xff43 => self.ppu.scx,
            0xff44 => self.ppu.ly_read(),
            0xff45 => self.ppu.lyc,
            0xff46 => self.dma,
            0xff47 => self.ppu.bgp,
            0xff48 => self.ppu.obp0,
            0xff49 => self.ppu.obp1,
            0xff4a => self.ppu.wy,
            0xff4b => self.ppu.wx,
            0xff4d => 0x7e | self.key1 | if self.clock.double() { 0x80 } else { 0 },
            0xff4f => 0xfe | self.vbk,
            0xff55 => self.hdma_left.unwrap_or(0xff),
            // No infrared light ever arrives (bit 1 set).
            0xff56 => 0x3e | (self.rp & 0xc1),
            0xff68 => self.ppu.bcps | 0x40,
            0xff69 => self.ppu.bg_pal[usize::from(self.ppu.bcps & 0x3f)],
            0xff6a => self.ppu.ocps | 0x40,
            0xff6b => self.ppu.obj_pal[usize::from(self.ppu.ocps & 0x3f)],
            0xff6c => 0xfe | self.ppu.opri,
            0xff70 => 0xf8 | self.svbk,
            0xff72..=0xff74 => self.undoc[usize::from(a - 0xff72)],
            0xff75 => 0x8f | self.undoc[3],
            0xff76 => {
                self.catch_up_audio(cpu);
                self.apu.pcm12()
            }
            0xff77 => {
                self.catch_up_audio(cpu);
                self.apu.pcm34()
            }
            _ => 0xff,
        }
    }

    fn write_io(&mut self, cpu: &mut Cpu, a: u16, v: u8) {
        self.sync(cpu);
        let now = self.clock.dots(cpu.cycles);
        let vram: *const Vram = self.vram();
        // SAFETY: the PPU only reads VRAM during these calls.
        let vram = unsafe { &*vram };
        match a {
            0xff00 => {
                let before = self.p1_low();
                self.p1_select = v & 0x30;
                if before & !self.p1_low() & 0x0f != 0 {
                    self.iflag |= IRQ_JOYPAD;
                }
            }
            0xff01 => self.sb = v,
            0xff02 => {
                self.sc = v & 0x83;
                if v & 0x81 == 0x81 {
                    // Internal clock: 8 bits at 8192 Hz (or 32 times faster), nobody answers.
                    self.serial_out.push(self.sb);
                    let per_bit = if v & 2 != 0 { 4 } else { 128 };
                    self.serial_end = Some(cpu.cycles + 8 * per_bit);
                }
            }
            0xff04 => {
                let bit = if self.clock.double() { 13 } else { 12 };
                let set = (self.timer.counter() >> bit) & 1 != 0;
                self.catch_up_audio(cpu);
                self.timer.write_div();
                self.apu.div_reset(set);
            }
            0xff05 => self.timer.write_tima(v),
            0xff06 => self.timer.write_tma(v),
            0xff07 => self.timer.write_tac(v),
            0xff0f => self.iflag = v & 0x1f,
            0xff10..=0xff3f => {
                self.catch_up_audio(cpu);
                self.apu.write(a, v);
            }
            0xff40 => {
                let ev = self.ppu.write_lcdc(v, now, vram);
                self.iflag |= ev.irq;
                self.frame_ready |= ev.frame;
                self.remap_vram(cpu);
            }
            0xff41 => self.iflag |= self.ppu.write_stat(v).irq,
            0xff42 => {
                self.ppu.before_write(now, vram);
                self.ppu.scy = v;
            }
            0xff43 => {
                self.ppu.before_write(now, vram);
                self.ppu.scx = v;
            }
            0xff45 => self.iflag |= self.ppu.write_lyc(v).irq,
            0xff46 => {
                self.dma = v;
                // One cycle to set up, then 160 to transfer; a DMA already running goes on
                // through the new one's set-up cycle.
                let at = cpu.cycles;
                if !self.oam_dma_busy(at + 1) {
                    self.dma_from = at + 1;
                }
                self.dma_to = at + 161;
                let src = u16::from(v) << 8;
                for i in 0..160u16 {
                    self.ppu.oam[usize::from(i)] = self.peek(src.wrapping_add(i));
                }
            }
            0xff47 => self.ppu.bgp = v,
            0xff48 => self.ppu.obp0 = v,
            0xff49 => self.ppu.obp1 = v,
            0xff4a => {
                self.ppu.before_write(now, vram);
                self.ppu.wy = v;
            }
            0xff4b => {
                self.ppu.before_write(now, vram);
                self.ppu.wx = v;
            }
            0xff4d => self.key1 = v & 1,
            0xff4f => {
                self.vbk = v & 1;
                self.map(cpu);
            }
            0xff51 => self.hdma_src = (self.hdma_src & 0x00f0) | (u16::from(v) << 8),
            0xff52 => self.hdma_src = (self.hdma_src & 0xff00) | u16::from(v & 0xf0),
            0xff53 => {
                self.hdma_dst = 0x8000 | (self.hdma_dst & 0x00f0) | (u16::from(v & 0x1f) << 8)
            }
            0xff54 => self.hdma_dst = (self.hdma_dst & 0x9f00) | u16::from(v & 0xf0),
            0xff55 => {
                if self.hdma_left.is_some() && v & 0x80 == 0 {
                    // Stops an HBlank transfer; HDMA5 then reads its remaining length with bit 7 set.
                    self.hdma_left = None;
                } else if v & 0x80 == 0 {
                    for _ in 0..=v & 0x7f {
                        self.hdma_copy(cpu);
                    }
                } else {
                    self.hdma_left = Some(v & 0x7f);
                }
            }
            0xff56 => self.rp = v & 0xc1,
            0xff68 => self.ppu.bcps = v & 0xbf,
            0xff69 => {
                self.ppu.before_write(now, vram);
                self.ppu.write_bcpd(v);
            }
            0xff6a => self.ppu.ocps = v & 0xbf,
            0xff6b => {
                self.ppu.before_write(now, vram);
                self.ppu.write_ocpd(v);
            }
            0xff6c => self.ppu.opri = v & 1,
            0xff70 => {
                self.svbk = v & 7;
                self.map(cpu);
            }
            0xff72..=0xff74 => self.undoc[usize::from(a - 0xff72)] = v,
            0xff75 => self.undoc[3] = v & 0x70,
            _ => {}
        }
        self.set_deadline(cpu);
    }

    /// 16 bytes from the HDMA source to VRAM; the CPU waits for them.
    fn hdma_copy(&mut self, cpu: &mut Cpu) {
        let bank = self.vram_off + usize::from(self.vbk & 1) * 0x2000;
        for i in 0..16u16 {
            let b = self.peek(self.hdma_src.wrapping_add(i));
            let d = usize::from(self.hdma_dst.wrapping_add(i) & 0x1fff);
            // SAFETY: inside the selected VRAM bank.
            unsafe { *self.ptr(bank + d) = b };
        }
        self.hdma_src = self.hdma_src.wrapping_add(16);
        self.hdma_dst = 0x8000 | (self.hdma_dst.wrapping_add(16) & 0x1fff);
        cpu.cycles += if self.clock.double() { 16 } else { 8 };
    }

    fn hdma_block(&mut self, cpu: &mut Cpu) {
        self.hdma_copy(cpu);
        self.hdma_left = match self.hdma_left {
            Some(0) | None => None,
            Some(n) => Some(n - 1),
        };
    }

    /// `stop`: switches the speed when KEY1 asks for it.
    pub fn stop(&mut self, cpu: &mut Cpu) {
        self.catch_up(cpu);
        if self.key1 & 1 != 0 {
            self.key1 = 0;
            let double = !self.clock.double();
            self.clock.set_double(cpu.cycles, double);
            cpu.double_speed = u8::from(double);
            // The switch takes 2050 machine cycles, during which DIV is held.
            cpu.cycles += 2050;
            self.timer.advance(cpu.cycles * 4);
            self.timer.write_div();
        }
        self.set_deadline(cpu);
    }

    /// The WRAM bank mapped at 0xD000 (1..7).
    pub fn wram_bank(&self) -> u8 {
        (self.svbk & 7).max(1)
    }

    pub fn rom_len(&self) -> usize {
        self.rom_len
    }
}
