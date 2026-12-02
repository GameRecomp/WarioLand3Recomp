// SPDX-License-Identifier: MIT
//! What generated code calls: memory accesses through the page tables, the SM83's operations on
//! [`Cpu`], and the runtime's entry points.
//!
//! The operations mirror the runtime's interpreter, cycle for cycle (each memory access adds its
//! machine cycle first); the difftests hold the two to each other.

use crate::Cpu;

// The runtime defines these (`rc-runtime`, `lifted`), with these names.
unsafe extern "Rust" {
    safe fn rc_read_slow(c: &mut Cpu, a: u16) -> u8;
    safe fn rc_write_slow(c: &mut Cpu, a: u16, v: u8);
    /// At the instruction at `at`, the deadline passed: catch up, take interrupts. False: leave
    /// (the program stops, or control went elsewhere); `pc` is set.
    pub safe fn rc_service(c: &mut Cpu, at: u16) -> bool;
    /// A call whose target is not lifted here: the dispatcher runs it until it returns.
    pub safe fn rc_call(c: &mut Cpu, target: u16);
    /// `halt` before the instruction at `next`: waits for an interrupt. False: leave (`pc` set).
    pub safe fn rc_halt(c: &mut Cpu, next: u16) -> bool;
    /// `stop`: the speed switch.
    pub safe fn rc_stop(c: &mut Cpu);
    /// An opcode the SM83 does not have.
    pub safe fn rc_illegal(c: &mut Cpu, at: u16, op: u8);
}

#[inline(always)]
pub fn rd(c: &mut Cpu, a: u16) -> u8 {
    c.cycles += 1;
    let p = c.read_page[usize::from(a >> 12)];
    if !p.is_null() {
        // SAFETY: a non-null page points at 4 KiB of mapped memory the runtime owns.
        unsafe { *p.add(usize::from(a & 0xfff)) }
    } else {
        rc_read_slow(c, a)
    }
}

#[inline(always)]
pub fn wr(c: &mut Cpu, a: u16, v: u8) {
    c.cycles += 1;
    let p = c.write_page[usize::from(a >> 12)];
    if !p.is_null() {
        // SAFETY: as in `rd`.
        unsafe { *p.add(usize::from(a & 0xfff)) = v }
    } else {
        rc_write_slow(c, a, v)
    }
}

#[inline(always)]
pub fn push16(c: &mut Cpu, v: u16) {
    let [lo, hi] = v.to_le_bytes();
    c.sp = c.sp.wrapping_sub(1);
    wr(c, c.sp, hi);
    c.sp = c.sp.wrapping_sub(1);
    wr(c, c.sp, lo);
}

#[inline(always)]
pub fn pop16(c: &mut Cpu) -> u16 {
    let lo = rd(c, c.sp);
    c.sp = c.sp.wrapping_add(1);
    let hi = rd(c, c.sp);
    c.sp = c.sp.wrapping_add(1);
    u16::from_le_bytes([lo, hi])
}

#[inline(always)]
pub fn bc(c: &Cpu) -> u16 {
    u16::from_be_bytes([c.b, c.c])
}
#[inline(always)]
pub fn de(c: &Cpu) -> u16 {
    u16::from_be_bytes([c.d, c.e])
}
#[inline(always)]
pub fn hl(c: &Cpu) -> u16 {
    u16::from_be_bytes([c.h, c.l])
}
#[inline(always)]
pub fn set_bc(c: &mut Cpu, v: u16) {
    [c.b, c.c] = v.to_be_bytes();
}
#[inline(always)]
pub fn set_de(c: &mut Cpu, v: u16) {
    [c.d, c.e] = v.to_be_bytes();
}
#[inline(always)]
pub fn set_hl(c: &mut Cpu, v: u16) {
    [c.h, c.l] = v.to_be_bytes();
}

#[inline(always)]
fn flags(c: &mut Cpu, z: bool, n: bool, h: bool, cy: bool) {
    c.fz = u8::from(z);
    c.fn_ = u8::from(n);
    c.fh = u8::from(h);
    c.fc = u8::from(cy);
}

/// The eight ALU operations on A: add, adc, sub, sbc, and, xor, or, cp.
#[inline(always)]
pub fn alu(c: &mut Cpu, op: u8, v: u8) {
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

#[inline(always)]
pub fn inc8(c: &mut Cpu, v: u8) -> u8 {
    let n = v.wrapping_add(1);
    c.fz = u8::from(n == 0);
    c.fn_ = 0;
    c.fh = u8::from(v & 0xf == 0xf);
    n
}

#[inline(always)]
pub fn dec8(c: &mut Cpu, v: u8) -> u8 {
    let n = v.wrapping_sub(1);
    c.fz = u8::from(n == 0);
    c.fn_ = 1;
    c.fh = u8::from(v & 0xf == 0);
    n
}

#[inline(always)]
pub fn add_hl(c: &mut Cpu, v: u16) {
    let h = hl(c);
    let r = u32::from(h) + u32::from(v);
    c.fn_ = 0;
    c.fh = u8::from((h & 0xfff) + (v & 0xfff) > 0xfff);
    c.fc = u8::from(r > 0xffff);
    set_hl(c, r as u16);
}

/// SP plus a signed byte, with the flags of `add sp,e` and `ld hl,sp+e`.
#[inline(always)]
pub fn sp_plus(c: &mut Cpu, e: u8) -> u16 {
    let sp = c.sp;
    let r = sp.wrapping_add(e as i8 as u16);
    let h = (sp & 0xf) + u16::from(e & 0xf) > 0xf;
    let cy = (sp & 0xff) + u16::from(e) > 0xff;
    flags(c, false, false, h, cy);
    r
}

#[inline(always)]
pub fn daa(c: &mut Cpu) {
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

/// `rlca`, `rrca`, `rla`, `rra` (op 0..3): Z cleared.
#[inline(always)]
pub fn rot_a(c: &mut Cpu, op: u8) {
    let a = c.a;
    let (r, cy) = match op {
        0 => (a.rotate_left(1), a >> 7),
        1 => (a.rotate_right(1), a & 1),
        2 => ((a << 1) | c.fc, a >> 7),
        _ => ((a >> 1) | (c.fc << 7), a & 1),
    };
    c.a = r;
    flags(c, false, false, false, cy != 0);
}

/// The `CB` rotates, shifts and `swap` (op 0..7) on v.
#[inline(always)]
pub fn cb_shift(c: &mut Cpu, op: u8, v: u8) -> u8 {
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

#[inline(always)]
pub fn bit(c: &mut Cpu, b: u8, v: u8) {
    c.fz = u8::from(v & (1 << b) == 0);
    c.fn_ = 0;
    c.fh = 1;
}

#[inline(always)]
pub fn cpl(c: &mut Cpu) {
    c.a = !c.a;
    c.fn_ = 1;
    c.fh = 1;
}

#[inline(always)]
pub fn scf(c: &mut Cpu) {
    c.fn_ = 0;
    c.fh = 0;
    c.fc = 1;
}

#[inline(always)]
pub fn ccf(c: &mut Cpu) {
    c.fn_ = 0;
    c.fh = 0;
    c.fc ^= 1;
}
