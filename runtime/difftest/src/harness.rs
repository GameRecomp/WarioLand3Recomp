// SPDX-License-Identifier: MIT
//! The machines the difftests compare: random states, put the same into two machines, and what
//! is compared afterwards.

use crate::ROM;
use rc_runtime::{Machine, NoBattery};

/// xorshift64*: a fixed sequence, so a failure repeats.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

pub fn machine() -> Machine {
    Machine::new(
        ROM,
        0x2000,
        Box::new(rc_platform::null::Null::default()),
        Box::new(NoBattery),
    )
}

/// Puts the same random state into both machines.
pub fn randomize(m: &mut Machine, r: &mut Rng, at: u16) {
    let (c, x) = m.parts();
    c.a = r.byte();
    c.b = r.byte();
    c.c = r.byte();
    c.d = r.byte();
    c.e = r.byte();
    c.h = r.byte();
    c.l = r.byte();
    c.set_f(r.byte());
    c.sp = 0xc100 + (r.next() % 0x1e00) as u16;
    c.ime = (r.next() & 1) as u8;
    c.pc = at;
    c.cycles = 1000;
    c.deadline = u64::MAX;
    // WRAM and HRAM, through the bus's own writes (WRAM banks as mapped).
    for a in (0xc000u16..0xe000).step_by(1) {
        let v = r.byte();
        x.bus.write_slow(c, a, v);
    }
    for a in 0xff80u16..0xffff {
        let v = r.byte();
        x.bus.write_slow(c, a, v);
    }
    c.cycles = 1000;
    c.deadline = u64::MAX;
    // A call into code that is not lifted returns at once: one instruction is the test.
    x.stop = true;
}

pub fn snapshot(m: &mut Machine) -> (Vec<u64>, Vec<u8>) {
    let (c, x) = m.parts();
    let regs = vec![
        c.a.into(),
        c.b.into(),
        c.c.into(),
        c.d.into(),
        c.e.into(),
        c.h.into(),
        c.l.into(),
        c.f().into(),
        c.sp.into(),
        c.pc.into(),
        c.ime.into(),
        c.ime_delay.into(),
        c.cycles,
        c.deadline,
        c.rom_bank.into(),
    ];
    let mut mem = Vec::new();
    for a in 0xc000u16..0xe000 {
        mem.push(x.bus.peek(a));
    }
    for a in 0xff80u16..=0xffff {
        mem.push(x.bus.peek(a));
    }
    (regs, mem)
}

pub const NAMES: [&str; 15] = [
    "a",
    "b",
    "c",
    "d",
    "e",
    "h",
    "l",
    "f",
    "sp",
    "pc",
    "ime",
    "ime_delay",
    "cycles",
    "deadline",
    "rom_bank",
];
