// SPDX-License-Identifier: MIT
//! Run traces for the code discovery (docs/PLAN.md, M1/M2): what the interpreter executed.
//!
//! - every instruction address executed, as (bank, address): exactly which ROM bytes are code;
//! - every call and `rst` target and interrupt vector: function entries;
//! - every `jp hl` (source and target): jump tables and computed jumps;
//! - every return that does not go back to its call's continuation: a shadow stack keeps each
//!   call's return address with the guest stack pointer it was pushed at, so frames the code took
//!   off the stack itself (a jump table popping the address `rst` pushed) are dropped quietly, and
//!   only real surprises remain: an address pushed and returned to (a computed jump), or a
//!   return address the code changed (returning past inline data).
//!
//! The file lists addresses only, no code or data of the game; it still stays local
//! (`traces/`, git-ignored), since it records how one person played.

use crate::bus::Bus;
use rc_abi::Cpu;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// A code address: ROM bank (0 for bank 0 and for RAM) and the CPU address.
pub type Loc = (u16, u16);

/// The bank an address belongs to while it runs: the mapped ROM bank for `0x4000..0x8000`, the
/// WRAM bank for `0xD000..0xE000`, else 0.
pub fn loc(cpu: &Cpu, bus: &Bus, pc: u16) -> Loc {
    match pc {
        0x4000..=0x7fff => (cpu.rom_bank, pc),
        0xd000..=0xdfff => (u16::from(bus.wram_bank()), pc),
        _ => (0, pc),
    }
}

#[derive(Default)]
pub struct Trace {
    pub executed: BTreeSet<Loc>,
    pub entries: BTreeSet<Loc>,
    /// `jp hl`: source → targets.
    pub indirect: BTreeMap<Loc, BTreeSet<Loc>>,
    /// Returns to somewhere other than the call's continuation: source → targets.
    pub odd_returns: BTreeMap<Loc, BTreeSet<Loc>>,
    /// (guest SP the return address sits at, the return address).
    shadow: Vec<(u16, u16)>,
}

/// What kind of instruction is about to run (decoded before it runs).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Call,
    Return,
    JpHl,
    Other,
}

pub fn kind(op: u8) -> Kind {
    match op {
        0xcd | 0xc4 | 0xcc | 0xd4 | 0xdc | 0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7
        | 0xff => Kind::Call,
        0xc9 | 0xd9 | 0xc0 | 0xc8 | 0xd0 | 0xd8 => Kind::Return,
        0xe9 => Kind::JpHl,
        _ => Kind::Other,
    }
}

impl Trace {
    /// Before an instruction at `from` of kind `k` (with `len` bytes) runs.
    pub fn before(&mut self, from: Loc) {
        self.executed.insert(from);
    }

    /// After it ran: `cpu.pc` is where it went; `sp_before` the stack pointer before it ran.
    pub fn after(&mut self, cpu: &Cpu, bus: &Bus, from: Loc, k: Kind, len: u16, sp_before: u16) {
        let next = from.1.wrapping_add(len);
        match k {
            Kind::Call if cpu.pc != next || cpu.sp != sp_before => {
                self.entries.insert(loc(cpu, bus, cpu.pc));
                self.shadow.push((cpu.sp, next));
            }
            Kind::Return if cpu.sp != sp_before => {
                // Frames below the return address were taken off the stack by the code itself.
                while self.shadow.last().is_some_and(|&(sp, _)| sp < sp_before) {
                    self.shadow.pop();
                }
                match self.shadow.last() {
                    Some(&(sp, ret)) if sp == sp_before => {
                        self.shadow.pop();
                        if ret != cpu.pc {
                            self.odd(cpu, bus, from);
                        }
                    }
                    _ => self.odd(cpu, bus, from),
                }
            }
            Kind::JpHl => {
                let to = loc(cpu, bus, cpu.pc);
                self.indirect.entry(from).or_default().insert(to);
            }
            _ => {}
        }
        if self.shadow.len() > 4096 {
            self.shadow.drain(..2048);
        }
    }

    fn odd(&mut self, cpu: &Cpu, bus: &Bus, from: Loc) {
        let to = loc(cpu, bus, cpu.pc);
        self.odd_returns.entry(from).or_default().insert(to);
    }

    /// An interrupt was entered: its vector is an entry, and its `reti` returns to `ret_to`
    /// (pushed at `sp`).
    pub fn interrupt(&mut self, vector: u16, ret_to: u16, sp: u16) {
        self.entries.insert((0, vector));
        self.shadow.push((sp, ret_to));
    }

    /// The trace as text: `x`, `e`, `j` and `r` lines (see the module documentation).
    pub fn to_text(&self, header: &str) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "# {header}");
        let _ = writeln!(
            s,
            "# x: executed, e: entry, j: jp hl source > target, r: odd return source > target"
        );
        let l = |(b, a): Loc| format!("{b:02x}:{a:04x}");
        for &x in &self.executed {
            let _ = writeln!(s, "x {}", l(x));
        }
        for &e in &self.entries {
            let _ = writeln!(s, "e {}", l(e));
        }
        for (&from, tos) in &self.indirect {
            for &to in tos {
                let _ = writeln!(s, "j {} > {}", l(from), l(to));
            }
        }
        for (&from, tos) in &self.odd_returns {
            for &to in tos {
                let _ = writeln!(s, "r {} > {}", l(from), l(to));
            }
        }
        s
    }
}
