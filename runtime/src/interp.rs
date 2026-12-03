// SPDX-License-Identifier: MIT
//! The SM83 interpreter: the reference for the difftests and frame comparisons, the whole game
//! before M3, and the fallback for code in RAM or not found statically.
//!
//! Every memory access advances the clock by one machine cycle first, so I/O sees the cycle on
//! which the hardware performs it; internal cycles are counted where the CPU spends them.

use crate::bus::Bus;
use rc_abi::Cpu;

#[inline(always)]
fn idle(c: &mut Cpu) {
    c.cycles += 1;
}

#[inline(always)]
pub fn read(c: &mut Cpu, b: &mut Bus, a: u16) -> u8 {
    c.cycles += 1;
    let p = c.read_page[usize::from(a >> 12)];
    if !p.is_null() {
        // SAFETY: a non-null page points at 4 KiB of mapped memory owned by the bus.
        unsafe { *p.add(usize::from(a & 0xfff)) }
    } else {
        b.read_slow(c, a)
    }
}

#[inline(always)]
pub fn write(c: &mut Cpu, b: &mut Bus, a: u16, v: u8) {
    c.cycles += 1;
    let p = c.write_page[usize::from(a >> 12)];
    if !p.is_null() {
        // SAFETY: as in `read`.
        unsafe { *p.add(usize::from(a & 0xfff)) = v }
    } else {
        b.write_slow(c, a, v)
    }
}

#[inline(always)]
fn fetch(c: &mut Cpu, b: &mut Bus) -> u8 {
    let v = read(c, b, c.pc);
    c.pc = c.pc.wrapping_add(1);
    v
}

#[inline(always)]
fn fetch16(c: &mut Cpu, b: &mut Bus) -> u16 {
    let lo = fetch(c, b);
    let hi = fetch(c, b);
    u16::from_le_bytes([lo, hi])
}

fn push(c: &mut Cpu, b: &mut Bus, v: u16) {
    let [lo, hi] = v.to_le_bytes();
    c.sp = c.sp.wrapping_sub(1);
    write(c, b, c.sp, hi);
    c.sp = c.sp.wrapping_sub(1);
    write(c, b, c.sp, lo);
}

fn pop(c: &mut Cpu, b: &mut Bus) -> u16 {
    let lo = read(c, b, c.sp);
    c.sp = c.sp.wrapping_add(1);
    let hi = read(c, b, c.sp);
    c.sp = c.sp.wrapping_add(1);
    u16::from_le_bytes([lo, hi])
}

fn bc(c: &Cpu) -> u16 {
    u16::from_be_bytes([c.b, c.c])
}
fn de(c: &Cpu) -> u16 {
    u16::from_be_bytes([c.d, c.e])
}
fn hl(c: &Cpu) -> u16 {
    u16::from_be_bytes([c.h, c.l])
}
fn set_bc(c: &mut Cpu, v: u16) {
    [c.b, c.c] = v.to_be_bytes();
}
fn set_de(c: &mut Cpu, v: u16) {
    [c.d, c.e] = v.to_be_bytes();
}
fn set_hl(c: &mut Cpu, v: u16) {
    [c.h, c.l] = v.to_be_bytes();
}

/// Register pair by index for `ld rr,nn`, `inc rr`, `add hl,rr` (BC, DE, HL, SP).
fn rr(c: &Cpu, i: u8) -> u16 {
    match i {
        0 => bc(c),
        1 => de(c),
        2 => hl(c),
        _ => c.sp,
    }
}

fn set_rr(c: &mut Cpu, i: u8, v: u16) {
    match i {
        0 => set_bc(c, v),
        1 => set_de(c, v),
        2 => set_hl(c, v),
        _ => c.sp = v,
    }
}

/// 8-bit operand by index (B, C, D, E, H, L, (HL), A).
#[inline(always)]
fn get_r(c: &mut Cpu, b: &mut Bus, i: u8) -> u8 {
    match i {
        0 => c.b,
        1 => c.c,
        2 => c.d,
        3 => c.e,
        4 => c.h,
        5 => c.l,
        6 => read(c, b, hl(c)),
        _ => c.a,
    }
}

#[inline(always)]
fn set_r(c: &mut Cpu, b: &mut Bus, i: u8, v: u8) {
    match i {
        0 => c.b = v,
        1 => c.c = v,
        2 => c.d = v,
        3 => c.e = v,
        4 => c.h = v,
        5 => c.l = v,
        6 => write(c, b, hl(c), v),
        _ => c.a = v,
    }
}

fn flags(c: &mut Cpu, z: bool, n: bool, h: bool, cy: bool) {
    c.fz = u8::from(z);
    c.fn_ = u8::from(n);
    c.fh = u8::from(h);
    c.fc = u8::from(cy);
}

/// The eight ALU operations on A (add, adc, sub, sbc, and, xor, or, cp).
fn alu(c: &mut Cpu, op: u8, v: u8) {
    let a = c.a;
    match op {
        0 | 1 => {
            let cin = if op == 1 { c.fc } else { 0 };
            let r = u16::from(a) + u16::from(v) + u16::from(cin);
            let h = (a & 0xf) + (v & 0xf) + cin > 0xf;
            c.a = r as u8;
            flags(c, r as u8 == 0, false, h, r > 0xff);
        }
        2 | 3 | 7 => {
            let cin = if op == 3 { c.fc } else { 0 };
            let r = i16::from(a) - i16::from(v) - i16::from(cin);
            let h = (a & 0xf) < (v & 0xf) + cin;
            if op != 7 {
                c.a = r as u8;
            }
            flags(c, r as u8 == 0, true, h, r < 0);
        }
        4 => {
            c.a = a & v;
            flags(c, c.a == 0, false, true, false);
        }
        5 => {
            c.a = a ^ v;
            flags(c, c.a == 0, false, false, false);
        }
        _ => {
            c.a = a | v;
            flags(c, c.a == 0, false, false, false);
        }
    }
}

fn cond(c: &Cpu, cc: u8) -> bool {
    match cc {
        0 => c.fz == 0,
        1 => c.fz != 0,
        2 => c.fc == 0,
        _ => c.fc != 0,
    }
}

/// SP plus a signed byte, with the flags of `add sp,e` and `ld hl,sp+e`.
fn sp_plus(c: &mut Cpu, e: u8) -> u16 {
    let sp = c.sp;
    let r = sp.wrapping_add(e as i8 as u16);
    let h = (sp & 0xf) + u16::from(e & 0xf) > 0xf;
    let cy = (sp & 0xff) + u16::from(e) > 0xff;
    flags(c, false, false, h, cy);
    r
}

fn daa(c: &mut Cpu) {
    let mut a = c.a;
    let mut cy = c.fc != 0;
    if c.fn_ == 0 {
        if cy || a > 0x99 {
            a = a.wrapping_add(0x60);
            cy = true;
        }
        if c.fh != 0 || a & 0x0f > 0x09 {
            a = a.wrapping_add(0x06);
        }
    } else {
        if cy {
            a = a.wrapping_sub(0x60);
        }
        if c.fh != 0 {
            a = a.wrapping_sub(0x06);
        }
    }
    c.a = a;
    c.fz = u8::from(a == 0);
    c.fh = 0;
    c.fc = u8::from(cy);
}

/// The `CB` prefix's rotates, shifts and `swap` (op 0..7) on v.
fn cb_shift(c: &mut Cpu, op: u8, v: u8) -> u8 {
    let (r, cy) = match op {
        0 => (v.rotate_left(1), v >> 7),
        1 => (v.rotate_right(1), v & 1),
        2 => ((v << 1) | c.fc, v >> 7),
        3 => ((v >> 1) | (c.fc << 7), v & 1),
        4 => (v << 1, v >> 7),
        5 => ((v >> 1) | (v & 0x80), v & 1),
        6 => (v.rotate_left(4), 0),
        _ => (v >> 1, v & 1),
    };
    flags(c, r == 0, false, false, cy != 0);
    r
}

fn prefix_cb(c: &mut Cpu, b: &mut Bus) {
    let op = fetch(c, b);
    let r = op & 7;
    let y = (op >> 3) & 7;
    match op >> 6 {
        0 => {
            let v = get_r(c, b, r);
            let v = cb_shift(c, y, v);
            set_r(c, b, r, v);
        }
        1 => {
            let v = get_r(c, b, r);
            c.fz = u8::from(v & (1 << y) == 0);
            c.fn_ = 0;
            c.fh = 1;
        }
        2 => {
            let v = get_r(c, b, r) & !(1 << y);
            set_r(c, b, r, v);
        }
        _ => {
            let v = get_r(c, b, r) | (1 << y);
            set_r(c, b, r, v);
        }
    }
}

/// Takes a pending interrupt if IME allows; returns true when one was entered.
pub fn interrupt(c: &mut Cpu, b: &mut Bus) -> bool {
    let pending = b.ie & b.iflag & 0x1f;
    if c.ime == 0 || pending == 0 {
        return false;
    }
    c.ime = 0;
    if b.halted {
        // Leaving halt takes a cycle of its own.
        b.halted = false;
        idle(c);
    }
    idle(c);
    idle(c);
    let [lo, hi] = c.pc.to_le_bytes();
    c.sp = c.sp.wrapping_sub(1);
    write(c, b, c.sp, hi);
    // The highest priority still pending after the high byte (which may have gone to IE); the
    // low byte's write comes too late to change it.
    let pending = b.ie & b.iflag & 0x1f;
    c.sp = c.sp.wrapping_sub(1);
    write(c, b, c.sp, lo);
    idle(c);
    if pending == 0 {
        c.pc = 0;
        return true;
    }
    let bit = pending.trailing_zeros() as u8;
    b.iflag &= !(1 << bit);
    c.pc = 0x40 + u16::from(bit) * 8;
    true
}

/// Runs one instruction (or a halted stretch up to the next event). Interrupts and `ei` are the
/// service's business at the boundary before ([`crate::machine::service`]).
/// A countdown `dec a; jr nz,-3` at `pc` (Wario Land 3's OAM DMA routine waits so) run whole at
/// once when no deadline falls inside it: A ends at 0, Z and N set, H clear, C kept; 4n - 1
/// machine cycles for A = n at the start (256 for 0). Exactly what stepping it gives, as the
/// loop touches nothing but A and the flags. Whether it ran.
pub fn skip_countdown(c: &mut Cpu, b: &Bus) -> bool {
    if b.halted || b.halt_bug {
        return false;
    }
    let pc = c.pc;
    if b.peek(pc) != 0x3d
        || b.peek(pc.wrapping_add(1)) != 0x20
        || b.peek(pc.wrapping_add(2)) != 0xfd
    {
        return false;
    }
    let n = if c.a == 0 { 256 } else { u64::from(c.a) };
    let cycles = 4 * n - 1;
    if c.cycles + cycles > c.deadline {
        return false;
    }
    c.cycles += cycles;
    c.a = 0;
    c.fz = 1;
    c.fn_ = 1;
    c.fh = 0;
    c.pc = pc.wrapping_add(3);
    true
}

pub fn step(c: &mut Cpu, b: &mut Bus) {
    if b.halted {
        if b.ie & b.iflag & 0x1f != 0 {
            // Leaving halt takes a cycle; the next instruction runs after the boundary (as in
            // lifted code: a service there cannot take an interrupt, IME being 0 here).
            b.halted = false;
            idle(c);
            return;
        } else {
            // Nothing happens until the next event: skip to it.
            c.cycles = c.cycles.max(c.deadline);
            return;
        }
    }
    let op = read(c, b, c.pc);
    if b.halt_bug {
        b.halt_bug = false;
    } else {
        c.pc = c.pc.wrapping_add(1);
    }
    execute(c, b, op);
}

#[inline(always)]
fn execute(c: &mut Cpu, b: &mut Bus, op: u8) {
    match op {
        0x00 => {}
        // ld rr,nn
        0x01 | 0x11 | 0x21 | 0x31 => {
            let v = fetch16(c, b);
            set_rr(c, op >> 4, v);
        }
        0x02 => write(c, b, bc(c), c.a),
        0x12 => write(c, b, de(c), c.a),
        0x22 => {
            let a = hl(c);
            write(c, b, a, c.a);
            set_hl(c, a.wrapping_add(1));
        }
        0x32 => {
            let a = hl(c);
            write(c, b, a, c.a);
            set_hl(c, a.wrapping_sub(1));
        }
        0x0a => c.a = read(c, b, bc(c)),
        0x1a => c.a = read(c, b, de(c)),
        0x2a => {
            let a = hl(c);
            c.a = read(c, b, a);
            set_hl(c, a.wrapping_add(1));
        }
        0x3a => {
            let a = hl(c);
            c.a = read(c, b, a);
            set_hl(c, a.wrapping_sub(1));
        }
        // inc rr / dec rr
        0x03 | 0x13 | 0x23 | 0x33 => {
            idle(c);
            let i = op >> 4;
            let v = rr(c, i).wrapping_add(1);
            set_rr(c, i, v);
        }
        0x0b | 0x1b | 0x2b | 0x3b => {
            idle(c);
            let i = op >> 4;
            let v = rr(c, i).wrapping_sub(1);
            set_rr(c, i, v);
        }
        // inc r / dec r
        0x04 | 0x0c | 0x14 | 0x1c | 0x24 | 0x2c | 0x34 | 0x3c => {
            let r = op >> 3;
            let v = get_r(c, b, r);
            let n = v.wrapping_add(1);
            c.fz = u8::from(n == 0);
            c.fn_ = 0;
            c.fh = u8::from(v & 0xf == 0xf);
            set_r(c, b, r, n);
        }
        0x05 | 0x0d | 0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d => {
            let r = op >> 3;
            let v = get_r(c, b, r);
            let n = v.wrapping_sub(1);
            c.fz = u8::from(n == 0);
            c.fn_ = 1;
            c.fh = u8::from(v & 0xf == 0);
            set_r(c, b, r, n);
        }
        // ld r,n
        0x06 | 0x0e | 0x16 | 0x1e | 0x26 | 0x2e | 0x36 | 0x3e => {
            let v = fetch(c, b);
            set_r(c, b, op >> 3, v);
        }
        0x07 => {
            let cy = c.a >> 7;
            c.a = c.a.rotate_left(1);
            flags(c, false, false, false, cy != 0);
        }
        0x0f => {
            let cy = c.a & 1;
            c.a = c.a.rotate_right(1);
            flags(c, false, false, false, cy != 0);
        }
        0x17 => {
            let cy = c.a >> 7;
            c.a = (c.a << 1) | c.fc;
            flags(c, false, false, false, cy != 0);
        }
        0x1f => {
            let cy = c.a & 1;
            c.a = (c.a >> 1) | (c.fc << 7);
            flags(c, false, false, false, cy != 0);
        }
        0x08 => {
            let a = fetch16(c, b);
            let [lo, hi] = c.sp.to_le_bytes();
            write(c, b, a, lo);
            write(c, b, a.wrapping_add(1), hi);
        }
        // add hl,rr
        0x09 | 0x19 | 0x29 | 0x39 => {
            idle(c);
            let h = hl(c);
            let v = rr(c, op >> 4);
            let r = u32::from(h) + u32::from(v);
            c.fn_ = 0;
            c.fh = u8::from((h & 0xfff) + (v & 0xfff) > 0xfff);
            c.fc = u8::from(r > 0xffff);
            set_hl(c, r as u16);
        }
        0x10 => {
            fetch(c, b);
            b.stop(c);
        }
        0x18 => {
            let e = fetch(c, b) as i8;
            idle(c);
            c.pc = c.pc.wrapping_add(e as u16);
        }
        0x20 | 0x28 | 0x30 | 0x38 => {
            let e = fetch(c, b) as i8;
            if cond(c, (op >> 3) & 3) {
                idle(c);
                c.pc = c.pc.wrapping_add(e as u16);
            }
        }
        0x27 => daa(c),
        0x2f => {
            c.a = !c.a;
            c.fn_ = 1;
            c.fh = 1;
        }
        0x37 => {
            c.fn_ = 0;
            c.fh = 0;
            c.fc = 1;
        }
        0x3f => {
            c.fn_ = 0;
            c.fh = 0;
            c.fc ^= 1;
        }
        0x76 => {
            if c.ime == 0 && b.ie & b.iflag & 0x1f != 0 {
                b.halt_bug = true;
            } else {
                b.halted = true;
            }
        }
        // ld r,r'
        0x40..=0x7f => {
            let v = get_r(c, b, op & 7);
            set_r(c, b, (op >> 3) & 7, v);
        }
        // alu a,r
        0x80..=0xbf => {
            let v = get_r(c, b, op & 7);
            alu(c, (op >> 3) & 7, v);
        }
        // ret cc
        0xc0 | 0xc8 | 0xd0 | 0xd8 => {
            idle(c);
            if cond(c, (op >> 3) & 3) {
                c.pc = pop(c, b);
                idle(c);
            }
        }
        // pop rr
        0xc1 | 0xd1 | 0xe1 => {
            let v = pop(c, b);
            set_rr(c, (op >> 4) & 3, v);
        }
        0xf1 => {
            let v = pop(c, b);
            c.a = (v >> 8) as u8;
            c.set_f(v as u8);
        }
        // jp cc,nn
        0xc2 | 0xca | 0xd2 | 0xda => {
            let a = fetch16(c, b);
            if cond(c, (op >> 3) & 3) {
                idle(c);
                c.pc = a;
            }
        }
        0xc3 => {
            let a = fetch16(c, b);
            idle(c);
            c.pc = a;
        }
        // call cc,nn
        0xc4 | 0xcc | 0xd4 | 0xdc => {
            let a = fetch16(c, b);
            if cond(c, (op >> 3) & 3) {
                idle(c);
                let pc = c.pc;
                push(c, b, pc);
                c.pc = a;
            }
        }
        // push rr
        0xc5 | 0xd5 | 0xe5 => {
            idle(c);
            let v = rr(c, (op >> 4) & 3);
            push(c, b, v);
        }
        0xf5 => {
            idle(c);
            let v = u16::from_be_bytes([c.a, c.f()]);
            push(c, b, v);
        }
        // alu a,n
        0xc6 | 0xce | 0xd6 | 0xde | 0xe6 | 0xee | 0xf6 | 0xfe => {
            let v = fetch(c, b);
            alu(c, (op >> 3) & 7, v);
        }
        // rst
        0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => {
            idle(c);
            let pc = c.pc;
            push(c, b, pc);
            c.pc = u16::from(op & 0x38);
        }
        0xc9 => {
            c.pc = pop(c, b);
            idle(c);
        }
        0xd9 => {
            c.pc = pop(c, b);
            idle(c);
            c.ime = 1;
            // A pending interrupt is taken before the next instruction.
            c.deadline = 0;
        }
        0xcb => prefix_cb(c, b),
        0xcd => {
            let a = fetch16(c, b);
            idle(c);
            let pc = c.pc;
            push(c, b, pc);
            c.pc = a;
        }
        0xe0 => {
            let a = 0xff00 | u16::from(fetch(c, b));
            write(c, b, a, c.a);
        }
        0xf0 => {
            let a = 0xff00 | u16::from(fetch(c, b));
            c.a = read(c, b, a);
        }
        0xe2 => write(c, b, 0xff00 | u16::from(c.c), c.a),
        0xf2 => c.a = read(c, b, 0xff00 | u16::from(c.c)),
        0xe8 => {
            let e = fetch(c, b);
            idle(c);
            idle(c);
            c.sp = sp_plus(c, e);
        }
        0xf8 => {
            let e = fetch(c, b);
            idle(c);
            let v = sp_plus(c, e);
            set_hl(c, v);
        }
        0xe9 => c.pc = hl(c),
        0xf9 => {
            idle(c);
            c.sp = hl(c);
        }
        0xea => {
            let a = fetch16(c, b);
            write(c, b, a, c.a);
        }
        0xfa => {
            let a = fetch16(c, b);
            c.a = read(c, b, a);
        }
        0xf3 => {
            c.ime = 0;
            c.ime_delay = 0;
        }
        0xfb => {
            // Takes effect after the next instruction (the service at the next boundary).
            c.ime_delay = 1;
            c.deadline = 0;
        }
        // The eleven opcodes the SM83 does not have lock it up; here they stop with a message.
        _ => panic!("illegal opcode {op:#04x} at {:#06x}", c.pc.wrapping_sub(1)),
    }
}

/// Machine cycles each opcode takes without a branch (taken branches add theirs): the table
/// the lifter's decoder must agree with (a test checks both).
pub fn base_cycles(op: u8) -> u8 {
    const T: [u8; 256] = [
        1, 3, 2, 2, 1, 1, 2, 1, 5, 2, 2, 2, 1, 1, 2, 1, //
        1, 3, 2, 2, 1, 1, 2, 1, 3, 2, 2, 2, 1, 1, 2, 1, //
        2, 3, 2, 2, 1, 1, 2, 1, 2, 2, 2, 2, 1, 1, 2, 1, //
        2, 3, 2, 2, 3, 3, 3, 1, 2, 2, 2, 2, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        2, 2, 2, 2, 2, 2, 1, 2, 1, 1, 1, 1, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        1, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1, 2, 1, //
        2, 3, 3, 4, 3, 4, 2, 4, 2, 4, 3, 0, 3, 6, 2, 4, //
        2, 3, 3, 0, 3, 4, 2, 4, 2, 4, 3, 0, 3, 0, 2, 4, //
        3, 3, 2, 0, 0, 4, 2, 4, 4, 1, 4, 0, 0, 0, 2, 4, //
        3, 3, 2, 1, 0, 4, 2, 4, 3, 2, 4, 1, 0, 0, 2, 4, //
    ];
    T[usize::from(op)]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bus with `code` at 0x0150 and the CPU about to run it.
    fn machine(code: &[u8]) -> (Cpu, Bus) {
        let mut rom = vec![0u8; 0x8000];
        rom[0x150..0x150 + code.len()].copy_from_slice(code);
        let b = Bus::new(&rom, 0x2000);
        let mut c = Cpu::after_boot_cgb();
        b.map(&mut c);
        c.pc = 0x150;
        c.deadline = u64::MAX;
        (c, b)
    }

    fn run(code: &[u8], steps: usize) -> (Cpu, Bus) {
        let (mut c, mut b) = machine(code);
        for _ in 0..steps {
            step(&mut c, &mut b);
        }
        (c, b)
    }

    #[test]
    fn a_countdown_skipped_is_the_countdown_stepped() {
        for a in [1u8, 2, 40, 0] {
            let (mut c1, mut b1) = machine(&[0x3d, 0x20, 0xfd]);
            let (mut c2, b2) = machine(&[0x3d, 0x20, 0xfd]);
            for c in [&mut c1, &mut c2] {
                c.a = a;
                c.fc = 1;
            }
            while c1.pc != 0x153 {
                step(&mut c1, &mut b1);
            }
            assert!(skip_countdown(&mut c2, &b2));
            assert_eq!(
                (c1.a, c1.fz, c1.fn_, c1.fh, c1.fc, c1.cycles, c1.pc),
                (c2.a, c2.fz, c2.fn_, c2.fh, c2.fc, c2.cycles, c2.pc),
                "a = {a}"
            );
        }
        // Not when a deadline falls inside it.
        let (mut c, b) = machine(&[0x3d, 0x20, 0xfd]);
        c.a = 40;
        c.deadline = c.cycles + 100;
        assert!(!skip_countdown(&mut c, &b));
    }

    #[test]
    fn arithmetic_and_flags() {
        // ld a,0x3a; add a,0xc6 -> 0x00, Z H C
        let (c, _) = run(&[0x3e, 0x3a, 0xc6, 0xc6], 2);
        assert_eq!((c.a, c.fz, c.fn_, c.fh, c.fc), (0, 1, 0, 1, 1));
        // ld a,0x45; sub 0x38; daa -> 0x07 (BCD 45 - 38)
        let (c, _) = run(&[0x3e, 0x45, 0xd6, 0x38, 0x27], 3);
        assert_eq!(c.a, 0x07);
    }

    #[test]
    fn call_ret_and_stack() {
        // call 0x0158; halt-free filler; at 0x158: ld b,0x42; ret
        let code = [
            0xcd, 0x58, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x42, 0xc9,
        ];
        let (c, _) = run(&code, 3);
        assert_eq!(c.b, 0x42);
        assert_eq!(c.pc, 0x153);
        assert_eq!(c.sp, 0xfffe);
        // call 6 + ld 2 + ret 4
        assert_eq!(c.cycles, 12);
    }

    #[test]
    fn mbc5_switches_banks() {
        let mut rom = vec![0u8; 0x10000];
        rom[3 * 0x4000] = 0x77;
        // ld a,3; ld (0x2000),a; ld a,(0x4000)
        rom[0x150..0x158].copy_from_slice(&[0x3e, 0x03, 0xea, 0x00, 0x20, 0xfa, 0x00, 0x40]);
        let mut b = Bus::new(&rom, 0);
        let mut c = Cpu::after_boot_cgb();
        b.map(&mut c);
        c.pc = 0x150;
        c.deadline = u64::MAX;
        for _ in 0..3 {
            step(&mut c, &mut b);
        }
        assert_eq!(c.a, 0x77);
        assert_eq!(c.rom_bank, 3);
    }

    #[test]
    fn the_decoder_agrees_with_the_table() {
        for op in 0..=255u8 {
            if op == 0xcb {
                continue;
            }
            let i = rc_sm83::decode(0, &[op, 0, 0]);
            if matches!(i.op, rc_sm83::Op::Illegal(_)) {
                continue;
            }
            assert_eq!(i.cycles, base_cycles(op), "opcode {op:#04x}");
        }
    }

    #[test]
    fn cycle_table_matches_the_interpreter() {
        // Every opcode without a branch taken (flags set so conditions fail: Z=1 C=1 for "nz/nc",
        // tested separately), from a fresh state, against the table.
        for op in 0..=255u8 {
            if matches!(op, 0xcb | 0x10 | 0x76)
                || matches!(
                    op,
                    0xd3 | 0xdb | 0xdd | 0xe3 | 0xe4 | 0xeb | 0xec | 0xed | 0xf4 | 0xfc | 0xfd
                )
            {
                continue;
            }
            let (mut c, mut b) = machine(&[op, 0x00, 0xc0]);
            c.set_f(0x90); // Z and C set: nz/nc fail
            c.sp = 0xd000;
            c.h = 0xc0;
            step(&mut c, &mut b);
            let not_taken = base_cycles(op);
            let ok = c.cycles == u64::from(not_taken)
                // z/c conditions pass with these flags and take their branch.
                || matches!(op, 0x28 | 0x38 | 0xc8 | 0xd8 | 0xca | 0xda | 0xcc | 0xdc);
            assert!(
                ok,
                "opcode {op:#04x}: {} cycles, table {not_taken}",
                c.cycles
            );
        }
    }
}
