// SPDX-License-Identifier: MIT
//! What lifted code links against. The lifted shards depend on this crate only, so a change in
//! the runtime or the hardware does not rebuild them (as in TechnoMageRecomp).
//!
//! The model (docs/ARCHITECTURE.md, "Runtime model"):
//!
//! - **State**: [`Cpu`] holds the SM83's registers, the four flags as separate bytes, the
//!   interrupt master enable, the cycle counter and the deadline of the next hardware event. Its
//!   layout is `repr(C)` and fixed: the Cranelift and WebAssembly back ends address its fields by
//!   offset ([`offsets`]).
//! - **Cycles**: lifted code counts machine cycles in [`Cpu::cycles`] exactly as the interpreter
//!   does (each memory access on its own cycle) and compares with [`Cpu::deadline`] before every
//!   instruction; only when it is reached does it call into the runtime ([`ops::rc_service`]): the
//!   hardware catches up, interrupts are taken, `ei` takes effect. The runtime lowers the deadline
//!   to "now" whenever an interrupt is due, so the lifted program and the interpreter take every
//!   interrupt at the same instruction. (Checking once per block is a later optimisation, M5.)
//! - **Memory**: sixteen 4 KiB pages. [`Cpu::read_page`] and [`Cpu::write_page`] point at the
//!   host memory behind each page as mapped now (ROM bank 0, the selected ROM bank, VRAM and WRAM
//!   banks, cartridge RAM); a null pointer sends the access to the runtime (MBC registers, OAM,
//!   I/O, HRAM, disabled cartridge RAM). Accesses to a constant address in a known region are
//!   resolved by the back ends at lift time.
//! - **Control flow**: a guest `call` is a host call; `ret` pops the guest return address into
//!   [`Cpu::pc`] and returns. After every call the caller compares `pc` with its own continuation
//!   and returns as well when they differ (the guest changed its stack: inline arguments, jump
//!   tables, a `pop` of the return address). The runtime's dispatcher then enters the lifted code
//!   at `pc` again: every block start is an entry, so nothing needs the host stack to match.

#![cfg_attr(not(test), no_std)]

/// The SM83's state as the lifted code and the runtime share it.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Cpu {
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    /// Zero, subtract, half carry, carry: each 0 or 1.
    pub fz: u8,
    pub fn_: u8,
    pub fh: u8,
    pub fc: u8,
    /// Interrupt master enable (0 or 1).
    pub ime: u8,
    /// `ei` takes effect after the next instruction: set by `ei`, moved to `ime` by the runtime.
    pub ime_delay: u8,
    /// 1 in the Color Game Boy's double speed mode (KEY1): a machine cycle is 2 dots, not 4.
    pub double_speed: u8,
    _pad: [u8; 2],
    pub sp: u16,
    pub pc: u16,
    /// The ROM bank mapped at `0x4000..0x8000` (MBC5: 9 bits).
    pub rom_bank: u16,
    _pad2: u16,
    /// Machine cycles since power-on.
    pub cycles: u64,
    /// When `cycles` reaches this, lifted code calls the runtime's `service`.
    pub deadline: u64,
    /// Host memory behind each 4 KiB page for reads; null: through the runtime.
    pub read_page: [*const u8; 16],
    /// The same for writes; null for ROM (MBC registers) and wherever a write has side effects.
    pub write_page: [*mut u8; 16],
    /// The runtime's own state, for the entry points lifted code calls.
    pub ctx: *mut core::ffi::c_void,
    /// The runtime's functions native code (Cranelift) calls, by number (`rc-emit-native`).
    pub helpers: *const usize,
}

/// A lifted function: runs the guest from block `start` until the code returns (`ret`) or leaves
/// in a way the dispatcher has to handle (with `pc` set).
pub type LiftedFn = fn(&mut Cpu, u16);

impl Cpu {
    /// The state after the Color Game Boy's boot ROM has handed over to a CGB cartridge.
    pub const fn after_boot_cgb() -> Cpu {
        Cpu {
            a: 0x11,
            b: 0x00,
            c: 0x00,
            d: 0xff,
            e: 0x56,
            h: 0x00,
            l: 0x0d,
            fz: 1,
            fn_: 0,
            fh: 0,
            fc: 0,
            ime: 0,
            ime_delay: 0,
            double_speed: 0,
            _pad: [0; 2],
            sp: 0xfffe,
            pc: 0x0100,
            rom_bank: 1,
            _pad2: 0,
            cycles: 0,
            deadline: 0,
            read_page: [core::ptr::null(); 16],
            write_page: [core::ptr::null_mut(); 16],
            ctx: core::ptr::null_mut(),
            helpers: core::ptr::null(),
        }
    }

    /// The F register as `push af` stores it.
    pub fn f(&self) -> u8 {
        (self.fz << 7) | (self.fn_ << 6) | (self.fh << 5) | (self.fc << 4)
    }

    pub fn set_f(&mut self, f: u8) {
        self.fz = (f >> 7) & 1;
        self.fn_ = (f >> 6) & 1;
        self.fh = (f >> 5) & 1;
        self.fc = (f >> 4) & 1;
    }
}

pub mod ops;

/// Field offsets the code-generating back ends use (checked by a test).
pub mod offsets {
    pub const A: usize = 0;
    pub const FZ: usize = 7;
    pub const IME: usize = 11;
    pub const SP: usize = 16;
    pub const PC: usize = 18;
    pub const ROM_BANK: usize = 20;
    pub const CYCLES: usize = 24;
    pub const DEADLINE: usize = 32;
    pub const READ_PAGE: usize = 40;
    pub const WRITE_PAGE: usize = 168;
    pub const CTX: usize = 296;
    pub const HELPERS: usize = 304;
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;

    #[test]
    fn layout_is_fixed() {
        assert_eq!(offset_of!(Cpu, a), offsets::A);
        assert_eq!(offset_of!(Cpu, fz), offsets::FZ);
        assert_eq!(offset_of!(Cpu, ime), offsets::IME);
        assert_eq!(offset_of!(Cpu, sp), offsets::SP);
        assert_eq!(offset_of!(Cpu, pc), offsets::PC);
        assert_eq!(offset_of!(Cpu, rom_bank), offsets::ROM_BANK);
        assert_eq!(offset_of!(Cpu, cycles), offsets::CYCLES);
        assert_eq!(offset_of!(Cpu, deadline), offsets::DEADLINE);
        assert_eq!(offset_of!(Cpu, read_page), offsets::READ_PAGE);
        if core::mem::size_of::<usize>() == 8 {
            assert_eq!(offset_of!(Cpu, write_page), offsets::WRITE_PAGE);
            assert_eq!(offset_of!(Cpu, ctx), offsets::CTX);
            assert_eq!(offset_of!(Cpu, helpers), offsets::HELPERS);
        }
    }

    #[test]
    fn f_round_trips() {
        let mut c = Cpu::after_boot_cgb();
        c.set_f(0xb0);
        assert_eq!((c.fz, c.fn_, c.fh, c.fc), (1, 0, 1, 1));
        assert_eq!(c.f(), 0xb0);
        c.set_f(0x0f);
        assert_eq!(c.f(), 0);
    }
}
