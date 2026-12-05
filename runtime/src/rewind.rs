// SPDX-License-Identifier: MIT
//! Rewind (the setting `rewind`, docs/PLAN.md M6): the machine's state at the end of every frame,
//! kept for as far back as [`BUDGET`] holds, to go back to frame by frame.
//!
//! A state is the CPU's registers, the bus's state ([`BusState`]: its registers, the PPU's and
//! the APU's) and the memory ([`Bus::ram`]: VRAM, WRAM, cartridge RAM, 80 KiB). The newest
//! state's memory is kept whole; each older one's only as its difference to the next newer one
//! (the bytes XOR, runs of equal bytes left out), which a frame keeps small: going back one state
//! applies one difference to the memory kept.
//!
//! The machine takes a state at the end of each frame ([`crate::machine`]), as VBlank begins and
//! after the host's buttons for the next frame were set: from it the next frame runs again exactly
//! as it ran. Rewinding puts a state back and runs one frame from it, so every frame shown while
//! rewinding is made as the game made it (the wider view, the tiles and the objects too).

use crate::bus::{Bus, BusState};
use rc_abi::Cpu;
use std::collections::VecDeque;

/// The bytes the states may take: about 1.9 KiB a frame in a level, so some two minutes.
pub const BUDGET: usize = 16 << 20;

/// A state but the memory.
struct Saved {
    cpu: Cpu,
    bus: BusState,
    /// This state's memory XOR the next newer one's, encoded ([`encode`]); empty for the newest.
    diff: Vec<u8>,
}

/// The states, oldest first.
#[derive(Default)]
pub struct History {
    states: VecDeque<Saved>,
    /// The newest state's memory.
    ram: Vec<u8>,
    /// The bytes the states take.
    bytes: usize,
}

/// What a state takes besides its difference.
const STATE_BYTES: usize = std::mem::size_of::<Saved>() + 512;

impl History {
    /// The states kept.
    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// The bytes the states take.
    pub fn bytes(&self) -> usize {
        self.bytes + self.ram.len()
    }

    /// Keeps the machine's state as it is now (the oldest go beyond [`BUDGET`]).
    pub fn push(&mut self, cpu: &Cpu, bus: &Bus) {
        let ram = bus.ram();
        if let Some(newest) = self.states.back_mut() {
            newest.diff = encode(&self.ram, ram);
            self.bytes += newest.diff.len();
            self.ram.copy_from_slice(ram);
        } else {
            self.ram = ram.to_vec();
        }
        self.states.push_back(Saved {
            cpu: *cpu,
            bus: bus.state(),
            diff: Vec::new(),
        });
        self.bytes += STATE_BYTES;
        while self.bytes() > BUDGET && self.states.len() > 1 {
            if let Some(old) = self.states.pop_front() {
                self.bytes -= STATE_BYTES + old.diff.len();
            }
        }
    }

    /// One state back: the newest is dropped, the one before becomes the newest. At the oldest
    /// it stays. Whether there is a state at all.
    pub fn back(&mut self) -> bool {
        if self.states.len() > 1 {
            if self.states.pop_back().is_some() {
                self.bytes -= STATE_BYTES;
            }
            if let Some(newest) = self.states.back_mut() {
                apply(&newest.diff, &mut self.ram);
                self.bytes -= newest.diff.len();
                newest.diff = Vec::new();
            }
        }
        !self.states.is_empty()
    }

    /// Puts the newest state back: the CPU's registers (its page tables, its context and helpers
    /// stay, and point at the memory as the state maps it), the bus and the memory.
    pub fn restore(&self, cpu: &mut Cpu, bus: &mut Bus) -> bool {
        let Some(newest) = self.states.back() else {
            return false;
        };
        let (ctx, helpers) = (cpu.ctx, cpu.helpers);
        *cpu = newest.cpu;
        cpu.ctx = ctx;
        cpu.helpers = helpers;
        bus.set_state(&newest.bus, &self.ram);
        bus.map(cpu);
        true
    }
}

/// `a` XOR `b` (the same length) as runs: the count of equal bytes skipped, the count of bytes
/// that follow, those bytes XOR; counts as LEB128.
fn encode(a: &[u8], b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let n = a.len().min(b.len());
    let mut i = 0;
    while i < n {
        let start = i;
        while i < n && a[i] == b[i] {
            i += 1;
        }
        if i == n {
            break;
        }
        let skip = i - start;
        // The bytes that differ, up to a run of 8 equal ones (shorter runs are cheaper inside).
        let from = i;
        let mut end = i;
        while i < n {
            if a[i] != b[i] {
                i += 1;
                end = i;
            } else if i - end >= 8 {
                break;
            } else {
                i += 1;
            }
        }
        i = end;
        leb(&mut out, skip);
        leb(&mut out, end - from);
        out.extend(a[from..end].iter().zip(&b[from..end]).map(|(x, y)| x ^ y));
    }
    out
}

/// XORs a difference [`encode`] made into `ram`: one of the two it was made of becomes the other.
fn apply(diff: &[u8], ram: &mut [u8]) {
    let mut at = 0;
    let mut i = 0;
    while i < diff.len() {
        let skip = read_leb(diff, &mut i);
        let len = read_leb(diff, &mut i);
        at += skip;
        for (r, d) in ram[at..at + len].iter_mut().zip(&diff[i..i + len]) {
            *r ^= d;
        }
        at += len;
        i += len;
    }
}

fn leb(out: &mut Vec<u8>, mut v: usize) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn read_leb(b: &[u8], i: &mut usize) -> usize {
    let mut v = 0;
    let mut shift = 0;
    while let Some(&x) = b.get(*i) {
        *i += 1;
        v |= usize::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            break;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_difference_turns_either_into_the_other() {
        let a: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut b = a.clone();
        for i in [0, 1, 3, 200, 201, 209, 4000, 4999] {
            b[i] ^= 0x5a;
        }
        b[300..700].fill(9);
        let d = encode(&a, &b);
        assert!(d.len() < 450, "{}", d.len());
        let mut x = a.clone();
        apply(&d, &mut x);
        assert_eq!(x, b);
        apply(&d, &mut x);
        assert_eq!(x, a);
        assert!(encode(&a, &a).is_empty());
    }

    #[test]
    fn states_go_back_one_by_one_and_stay_at_the_oldest() {
        let mut bus = Bus::new(&[0; 0x8000], 0x2000);
        let mut cpu = Cpu::after_boot_cgb();
        let mut h = History::default();
        assert!(!h.back());
        for i in 0..5u8 {
            bus.wram_and_sram_mut().0[100] = i;
            cpu.a = i;
            h.push(&cpu, &bus);
        }
        for i in (0..4u8).rev() {
            assert!(h.back());
            assert!(h.restore(&mut cpu, &mut bus));
            assert_eq!((cpu.a, bus.wram_banks()[100]), (i, i));
        }
        assert!(h.back());
        assert_eq!(h.len(), 1);
        // On from there: the memory is the oldest's again.
        bus.wram_and_sram_mut().0[100] = 42;
        h.push(&cpu, &bus);
        assert!(h.back() && h.restore(&mut cpu, &mut bus));
        assert_eq!(bus.wram_banks()[100], 0);
    }
}
