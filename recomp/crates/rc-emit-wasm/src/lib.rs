// SPDX-License-Identifier: MIT
//! Lifted code as a WebAssembly module, for playing in the browser.
//!
//! The same functions and blocks as the other back ends (`rc_discover::layout`), each a function
//! `(cpu: i32, start: i32)`. The module is not a program of its own: it runs on the player's
//! runtime module (`warioland3-web`) and shares its memory and its function table. It imports:
//!
//! | import | what |
//! |---|---|
//! | `env.memory` | the runtime's linear memory (the CPU state is in it) |
//! | `env.table` | the runtime's function table; this module's functions go to `env.table_base` on |
//! | `env.table_base` | the first slot the page grew the table by for this module |
//! | `rc.exec`, `rc.service`, `rc.call`, `rc.halt`, `rc.push16`, `rc.pop16`, `rc.illegal` | the runtime's helpers, as native code reaches them through `Cpu::helpers` |
//!
//! Control flow, cycles and the deadline check are the module's own (a function's blocks are the
//! cases of a `br_table` in a `loop`, in address order, so falling through costs nothing);
//! calls between lifted functions are direct; an instruction's other work is the runtime's `exec`.
//! The custom section `rc.entries` lists the block starts: (bank << 16 | address, function index)
//! as little-endian u32 pairs; the runtime calls function `i` as table slot `table_base + i`.
//!
//! The output is a function of the input only.

use rc_discover::layout::{layout, Layout};
use rc_discover::{CodeMap, Loc};
use rc_sm83::{Cond, Ind, Op, R16, R8};
use std::collections::{BTreeMap, HashMap};
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, CustomSection, ElementSection, Elements, EntityType,
    FunctionSection, GlobalType, ImportSection, Instruction as I, MemArg, MemoryType, Module,
    RefType, TableType, TypeSection, ValType,
};

/// Field offsets in `Cpu` on wasm32 (the same as on 64-bit hosts up to `read_page`).
mod layout_wasm {
    pub const H: u64 = 5;
    pub const L: u64 = 6;
    pub const FZ: u64 = 7;
    pub const FC: u64 = 10;
    pub const IME: u64 = 11;
    pub const PC: u64 = 18;
    pub const CYCLES: u64 = 24;
    pub const DEADLINE: u64 = 32;
    pub const FN: u64 = 8;
    pub const FH: u64 = 9;
    pub const IME_DELAY: u64 = 12;
    pub const SP: u64 = 16;
    /// The page tables (4-byte pointers on wasm32).
    pub const READ_PAGE: u64 = 40;
    pub const WRITE_PAGE: u64 = 104;
}
use layout_wasm::*;

/// The helpers' function indices (imports come first).
const H_EXEC: u32 = 0;
const H_SERVICE: u32 = 1;
const H_CALL: u32 = 2;
const H_HALT: u32 = 3;
const H_PUSH16: u32 = 4;
const H_POP16: u32 = 5;
const H_ILLEGAL: u32 = 6;
const H_READ: u32 = 7;
const H_WRITE: u32 = 8;
const H_CBSHIFT: u32 = 9;
const HELPERS: u32 = 10;

/// Locals: 0 cpu, 1 start; then pc (i32), cycles (i64), and scratch: an address, a page, a
/// value, a second value (i32).
const CPU: u32 = 0;
const PC_L: u32 = 2;
const CYC: u32 = 3;
const A: u32 = 4;
const P: u32 = 5;
const V: u32 = 6;
const W: u32 = 7;

fn reg_off(r: R8) -> Option<u64> {
    match r {
        R8::A => Some(0),
        R8::B => Some(1),
        R8::C => Some(2),
        R8::D => Some(3),
        R8::E => Some(4),
        R8::H => Some(5),
        R8::L => Some(6),
        R8::Mhl => None,
    }
}

fn pair_off(r: R16) -> Option<(u64, u64)> {
    match r {
        R16::BC => Some((1, 2)),
        R16::DE => Some((3, 4)),
        R16::HL => Some((5, 6)),
        _ => None,
    }
}

fn key((b, a): Loc) -> u32 {
    (u32::from(b) << 16) | u32::from(a)
}

fn mem(offset: u64, align: u32) -> MemArg {
    MemArg {
        offset,
        align,
        target: wasm_encoder::MemArgTarget::Memory(0),
        ordering: None,
    }
}

/// Builds a function body.
struct Body<'a> {
    ins: Vec<I<'static>>,
    /// Blocks and ifs entered inside the current case (for branch depths to the loop).
    extra: u32,
    /// The case's depth to the loop, when no construct is open inside it.
    to_loop: u32,
    lay: &'a Layout,
    map: &'a CodeMap,
    inline_tables: &'a [Loc],
    func: Loc,
    cases: &'a HashMap<u16, u32>,
    func_index: &'a HashMap<u32, u32>,
    rom: &'a rc_gb::Rom<'a>,
}

impl Body<'_> {
    fn i(&mut self, x: I<'static>) {
        self.ins.push(x);
    }

    fn add_cycles(&mut self, n: i64) {
        if n != 0 {
            self.i(I::LocalGet(CYC));
            self.i(I::I64Const(n));
            self.i(I::I64Add);
            self.i(I::LocalSet(CYC));
        }
    }

    fn flush(&mut self) {
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(CYC));
        self.i(I::I64Store(mem(CYCLES, 3)));
    }

    fn reload(&mut self) {
        self.i(I::LocalGet(CPU));
        self.i(I::I64Load(mem(CYCLES, 3)));
        self.i(I::LocalSet(CYC));
    }

    /// Calls a helper (the CPU first, then what `args` pushes), with the cycles written back
    /// before and read again after.
    fn helper(&mut self, h: u32, args: &[I<'static>]) {
        self.flush();
        self.i(I::LocalGet(CPU));
        for a in args {
            self.i(a.clone());
        }
        self.i(I::Call(h));
        self.reload();
    }

    fn leave(&mut self) {
        self.flush();
        self.i(I::Return);
    }

    fn set_pc(&mut self, pc: u16) {
        self.i(I::LocalGet(CPU));
        self.i(I::I32Const(i32::from(pc)));
        self.i(I::I32Store16(mem(PC, 1)));
    }

    fn goto(&mut self, at: Loc, t: u16) {
        let l = match t {
            0x0000..=0x3fff => Some((0, t)),
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        };
        match l {
            Some(l)
                if self.lay.owner.get(&l) == Some(&self.func) && self.cases.contains_key(&t) =>
            {
                self.i(I::I32Const(i32::from(t)));
                self.i(I::LocalSet(PC_L));
                self.i(I::Br(self.to_loop + self.extra));
            }
            _ => {
                self.set_pc(t);
                self.leave();
            }
        }
    }

    fn cond(&mut self, c: Cond) {
        let (off, want) = match c {
            Cond::NZ => (FZ, 0),
            Cond::Z => (FZ, 1),
            Cond::NC => (FC, 0),
            Cond::C => (FC, 1),
        };
        self.i(I::LocalGet(CPU));
        self.i(I::I32Load8U(mem(off, 0)));
        if want == 0 {
            self.i(I::I32Eqz);
        }
    }

    fn open_if(&mut self) {
        self.i(I::If(BlockType::Empty));
        self.extra += 1;
    }

    fn close(&mut self) {
        self.i(I::End);
        self.extra -= 1;
    }

    fn boundary(&mut self, a: u16) {
        self.i(I::LocalGet(CYC));
        self.i(I::LocalGet(CPU));
        self.i(I::I64Load(mem(DEADLINE, 3)));
        self.i(I::I64GeU);
        self.open_if();
        self.helper(H_SERVICE, &[I::I32Const(i32::from(a))]);
        self.i(I::I32Eqz);
        self.open_if();
        self.i(I::Return);
        self.close();
        self.close();
    }

    fn call(&mut self, at: Loc, t: u16, next: u16) {
        let l = match t {
            0x0000..=0x3fff => Some((0, t)),
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        };
        let callee = l.and_then(|l| {
            self.lay
                .owner
                .get(&l)
                .copied()
                .filter(|_| self.map.code.contains_key(&l))
        });
        self.flush();
        self.i(I::LocalGet(CPU));
        self.i(I::I32Const(i32::from(t)));
        match callee {
            Some(f) => self.i(I::Call(self.func_index[&key(f)])),
            None => self.i(I::Call(H_CALL)),
        }
        self.reload();
        let nl = (at.0, next);
        if self.inline_tables.contains(&(0, t)) || !self.map.code.contains_key(&nl) {
            self.leave();
            return;
        }
        self.i(I::LocalGet(CPU));
        self.i(I::I32Load16U(mem(PC, 1)));
        self.i(I::I32Const(i32::from(next)));
        self.i(I::I32Ne);
        self.open_if();
        self.i(I::Return);
        self.close();
        self.goto(at, next);
    }

    fn byte(&mut self, off: u64) {
        self.i(I::LocalGet(CPU));
        self.i(I::I32Load8U(mem(off, 0)));
    }

    /// Stores the value in local `v` at byte `off`.
    fn set_byte_from(&mut self, off: u64, v: u32) {
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(v));
        self.i(I::I32Store8(mem(off, 0)));
    }

    fn set_byte_const(&mut self, off: u64, c: i32) {
        self.i(I::LocalGet(CPU));
        self.i(I::I32Const(c));
        self.i(I::I32Store8(mem(off, 0)));
    }

    /// Pushes a register pair's value.
    fn pair(&mut self, hi: u64, lo: u64) {
        self.byte(hi);
        self.i(I::I32Const(8));
        self.i(I::I32Shl);
        self.byte(lo);
        self.i(I::I32Or);
    }

    /// Stores the value in local `v` into a pair.
    fn set_pair_from(&mut self, hi: u64, lo: u64, v: u32) {
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(v));
        self.i(I::I32Const(8));
        self.i(I::I32ShrU);
        self.i(I::I32Store8(mem(hi, 0)));
        self.set_byte_from(lo, v);
    }

    /// Reads the byte at the address in local `A` into local `V` (as `rc_abi::ops::rd`).
    fn rd(&mut self) {
        self.add_cycles(1);
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(A));
        self.i(I::I32Const(12));
        self.i(I::I32ShrU);
        self.i(I::I32Const(2));
        self.i(I::I32Shl);
        self.i(I::I32Add);
        self.i(I::I32Load(mem(READ_PAGE, 2)));
        self.i(I::LocalTee(P));
        self.i(I::If(BlockType::Empty));
        self.i(I::LocalGet(P));
        self.i(I::LocalGet(A));
        self.i(I::I32Const(0xfff));
        self.i(I::I32And);
        self.i(I::I32Add);
        self.i(I::I32Load8U(mem(0, 0)));
        self.i(I::LocalSet(V));
        self.i(I::Else);
        self.flush();
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(A));
        self.i(I::Call(H_READ));
        self.i(I::LocalSet(V));
        self.reload();
        self.i(I::End);
    }

    /// Writes local `V` to the address in local `A` (as `rc_abi::ops::wr`).
    fn wr(&mut self) {
        self.add_cycles(1);
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(A));
        self.i(I::I32Const(12));
        self.i(I::I32ShrU);
        self.i(I::I32Const(2));
        self.i(I::I32Shl);
        self.i(I::I32Add);
        self.i(I::I32Load(mem(WRITE_PAGE, 2)));
        self.i(I::LocalTee(P));
        self.i(I::If(BlockType::Empty));
        self.i(I::LocalGet(P));
        self.i(I::LocalGet(A));
        self.i(I::I32Const(0xfff));
        self.i(I::I32And);
        self.i(I::I32Add);
        self.i(I::LocalGet(V));
        self.i(I::I32Store8(mem(0, 0)));
        self.i(I::Else);
        self.flush();
        self.i(I::LocalGet(CPU));
        self.i(I::LocalGet(A));
        self.i(I::LocalGet(V));
        self.i(I::Call(H_WRITE));
        self.reload();
        self.i(I::End);
    }

    /// Operand `r` into local `V`.
    fn get8(&mut self, r: R8) {
        match reg_off(r) {
            Some(off) => {
                self.byte(off);
                self.i(I::LocalSet(V));
            }
            None => {
                self.pair(H, L);
                self.i(I::LocalSet(A));
                self.rd();
            }
        }
    }

    /// Local `V` into operand `r`.
    fn set8(&mut self, r: R8) {
        match reg_off(r) {
            Some(off) => self.set_byte_from(off, V),
            None => {
                self.pair(H, L);
                self.i(I::LocalSet(A));
                self.wr();
            }
        }
    }

    /// A `ld a,(..)` / `ld (..),a` operand's address into local `A`; how HL steps after.
    fn ind_addr(&mut self, ind: Ind) -> i32 {
        let step = match ind {
            Ind::BC => {
                self.pair(1, 2);
                0
            }
            Ind::DE => {
                self.pair(3, 4);
                0
            }
            Ind::HLInc => {
                self.pair(H, L);
                1
            }
            Ind::HLDec => {
                self.pair(H, L);
                -1
            }
            Ind::Abs(nn) => {
                self.i(I::I32Const(i32::from(nn)));
                0
            }
            Ind::High(n) => {
                self.i(I::I32Const(0xff00 | i32::from(n)));
                0
            }
            Ind::HighC => {
                self.byte(2);
                self.i(I::I32Const(0xff00));
                self.i(I::I32Or);
                0
            }
        };
        self.i(I::LocalSet(A));
        step
    }

    fn step_hl(&mut self, step: i32) {
        if step != 0 {
            self.i(I::LocalGet(A));
            self.i(I::I32Const(step));
            self.i(I::I32Add);
            self.i(I::I32Const(0xffff));
            self.i(I::I32And);
            self.i(I::LocalSet(W));
            self.set_pair_from(H, L, W);
        }
    }

    /// Stores the i32 boolean on the stack as a flag byte (through local `A`, so `V`, `W` and
    /// `P` keep what they hold).
    fn flag_from_stack(&mut self, off: u64) {
        self.i(I::LocalSet(A));
        self.set_byte_from(off, A);
    }

    /// The ALU operation `op` on A with local `V`.
    fn alu(&mut self, op: u8) {
        match op {
            0..=3 | 7 => {
                let sub = !matches!(op, 0 | 1);
                // P = carry in.
                if op == 1 || op == 3 {
                    self.byte(FC);
                } else {
                    self.i(I::I32Const(0));
                }
                self.i(I::LocalSet(P));
                // W = result (unmasked).
                self.byte(0);
                self.i(I::LocalGet(V));
                self.i(I::LocalGet(P));
                if sub {
                    self.i(I::I32Add);
                    self.i(I::I32Sub);
                } else {
                    self.i(I::I32Add);
                    self.i(I::I32Add);
                }
                self.i(I::LocalSet(W));
                // H.
                self.byte(0);
                self.i(I::I32Const(0xf));
                self.i(I::I32And);
                self.i(I::LocalGet(V));
                self.i(I::I32Const(0xf));
                self.i(I::I32And);
                self.i(I::LocalGet(P));
                self.i(I::I32Add);
                if sub {
                    self.i(I::I32LtU);
                } else {
                    self.i(I::I32Add);
                    self.i(I::I32Const(0xf));
                    self.i(I::I32GtU);
                }
                self.i(I::LocalSet(A));
                self.set_byte_from(FH, A);
                // C.
                if sub {
                    self.byte(0);
                    self.i(I::LocalGet(V));
                    self.i(I::LocalGet(P));
                    self.i(I::I32Add);
                    self.i(I::I32LtU);
                } else {
                    self.i(I::LocalGet(W));
                    self.i(I::I32Const(0xff));
                    self.i(I::I32GtU);
                }
                self.flag_from_stack(FC);
                // Z, N, A.
                self.i(I::LocalGet(W));
                self.i(I::I32Const(0xff));
                self.i(I::I32And);
                self.i(I::LocalSet(W));
                if op != 7 {
                    self.set_byte_from(0, W);
                }
                self.i(I::LocalGet(W));
                self.i(I::I32Eqz);
                self.flag_from_stack(FZ);
                self.set_byte_const(FN, i32::from(sub));
            }
            _ => {
                self.byte(0);
                self.i(I::LocalGet(V));
                self.i(match op {
                    4 => I::I32And,
                    5 => I::I32Xor,
                    _ => I::I32Or,
                });
                self.i(I::LocalSet(W));
                self.set_byte_from(0, W);
                self.i(I::LocalGet(W));
                self.i(I::I32Eqz);
                self.flag_from_stack(FZ);
                self.set_byte_const(FN, 0);
                self.set_byte_const(FH, i32::from(op == 4));
                self.set_byte_const(FC, 0);
            }
        }
    }

    /// The instructions the module does itself; false: the runtime's `exec`.
    fn inline(&mut self, op: Op, len: i64) -> bool {
        match op {
            Op::Nop => self.add_cycles(len),
            Op::Ld(d, s) => {
                self.add_cycles(len);
                self.get8(s);
                self.set8(d);
            }
            Op::LdImm(d, n) => {
                self.add_cycles(len);
                self.i(I::I32Const(i32::from(n)));
                self.i(I::LocalSet(V));
                self.set8(d);
            }
            Op::LdImm16(r, nn) => {
                self.add_cycles(len);
                self.i(I::I32Const(i32::from(nn)));
                self.i(I::LocalSet(W));
                match pair_off(r) {
                    Some((h, l)) => self.set_pair_from(h, l, W),
                    None => {
                        self.i(I::LocalGet(CPU));
                        self.i(I::LocalGet(W));
                        self.i(I::I32Store16(mem(SP, 1)));
                    }
                }
            }
            Op::LoadA(ind) => {
                self.add_cycles(len);
                let step = self.ind_addr(ind);
                self.rd();
                self.set_byte_from(0, V);
                self.step_hl(step);
            }
            Op::StoreA(ind) => {
                self.add_cycles(len);
                let step = self.ind_addr(ind);
                self.byte(0);
                self.i(I::LocalSet(V));
                self.wr();
                self.step_hl(step);
            }
            Op::Inc(r) | Op::Dec(r) => {
                let inc = matches!(op, Op::Inc(_));
                self.add_cycles(len);
                self.get8(r);
                // H from the old value.
                self.i(I::LocalGet(V));
                self.i(I::I32Const(0xf));
                self.i(I::I32And);
                self.i(I::I32Const(if inc { 0xf } else { 0 }));
                self.i(I::I32Eq);
                self.flag_from_stack(FH);
                self.i(I::LocalGet(V));
                self.i(I::I32Const(if inc { 1 } else { -1 }));
                self.i(I::I32Add);
                self.i(I::I32Const(0xff));
                self.i(I::I32And);
                self.i(I::LocalSet(V));
                self.i(I::LocalGet(V));
                self.i(I::I32Eqz);
                self.flag_from_stack(FZ);
                self.set_byte_const(FN, i32::from(!inc));
                self.set8(r);
            }
            Op::Inc16(r) | Op::Dec16(r) if pair_off(r).is_some() => {
                self.add_cycles(len + 1);
                let (h, l) = pair_off(r).unwrap();
                self.pair(h, l);
                self.i(I::I32Const(if matches!(op, Op::Inc16(_)) { 1 } else { -1 }));
                self.i(I::I32Add);
                self.i(I::I32Const(0xffff));
                self.i(I::I32And);
                self.i(I::LocalSet(W));
                self.set_pair_from(h, l, W);
            }
            Op::Alu(alu, r) => {
                self.add_cycles(len);
                self.get8(r);
                self.alu(alu as u8);
            }
            Op::AluImm(alu, n) => {
                self.add_cycles(len);
                self.i(I::I32Const(i32::from(n)));
                self.i(I::LocalSet(V));
                self.alu(alu as u8);
            }
            Op::Bit(b, r) => {
                self.add_cycles(len);
                self.get8(r);
                self.i(I::LocalGet(V));
                self.i(I::I32Const(1 << b));
                self.i(I::I32And);
                self.i(I::I32Eqz);
                self.flag_from_stack(FZ);
                self.set_byte_const(FN, 0);
                self.set_byte_const(FH, 1);
            }
            Op::Res(b, r) | Op::Set(b, r) => {
                self.add_cycles(len);
                self.get8(r);
                self.i(I::LocalGet(V));
                if matches!(op, Op::Res(..)) {
                    self.i(I::I32Const(i32::from(!(1u8 << b))));
                    self.i(I::I32And);
                } else {
                    self.i(I::I32Const(i32::from(1u8 << b)));
                    self.i(I::I32Or);
                }
                self.i(I::LocalSet(V));
                self.set8(r);
            }
            Op::Shift(sh, r) => {
                self.add_cycles(len);
                self.get8(r);
                self.flush();
                self.i(I::LocalGet(CPU));
                self.i(I::I32Const(sh as i32));
                self.i(I::LocalGet(V));
                self.i(I::Call(H_CBSHIFT));
                self.i(I::LocalSet(V));
                self.reload();
                self.set8(r);
            }
            Op::Di => {
                self.add_cycles(len);
                self.set_byte_const(IME, 0);
                self.set_byte_const(IME_DELAY, 0);
            }
            Op::Ei => {
                self.add_cycles(len);
                self.set_byte_const(IME_DELAY, 1);
                self.i(I::LocalGet(CPU));
                self.i(I::I64Const(0));
                self.i(I::I64Store(mem(DEADLINE, 3)));
            }
            _ => return false,
        }
        true
    }

    /// One instruction; whether control falls through to the next.
    fn insn(&mut self, at: Loc) -> bool {
        let a = at.1;
        let insn = self.map.code[&at].insn;
        let next = a.wrapping_add(u16::from(insn.len));
        let len = i64::from(insn.len);
        self.boundary(a);
        match insn.op {
            Op::Halt => {
                self.add_cycles(len);
                self.helper(H_HALT, &[I::I32Const(i32::from(next))]);
                self.i(I::I32Eqz);
                self.open_if();
                self.i(I::Return);
                self.close();
                true
            }
            Op::Jp(None, t) | Op::Jr(None, t) => {
                self.add_cycles(len + 1);
                self.goto(at, t);
                false
            }
            Op::Jp(Some(c), t) | Op::Jr(Some(c), t) => {
                self.add_cycles(len);
                self.cond(c);
                self.open_if();
                self.add_cycles(1);
                self.goto(at, t);
                self.close();
                true
            }
            Op::JpHl => {
                self.add_cycles(len);
                self.i(I::LocalGet(CPU));
                self.i(I::LocalGet(CPU));
                self.i(I::I32Load8U(mem(H, 0)));
                self.i(I::I32Const(8));
                self.i(I::I32Shl);
                self.i(I::LocalGet(CPU));
                self.i(I::I32Load8U(mem(L, 0)));
                self.i(I::I32Or);
                self.i(I::I32Store16(mem(PC, 1)));
                self.leave();
                false
            }
            Op::Call(cc, t) => {
                self.add_cycles(len);
                if let Some(c) = cc {
                    self.cond(c);
                    self.open_if();
                }
                self.add_cycles(1);
                self.helper(H_PUSH16, &[I::I32Const(i32::from(next))]);
                self.call(at, t, next);
                if cc.is_some() {
                    self.close();
                    true
                } else {
                    false
                }
            }
            Op::Rst(t) => {
                self.add_cycles(len + 1);
                self.helper(H_PUSH16, &[I::I32Const(i32::from(next))]);
                self.call(at, t, next);
                false
            }
            Op::Ret(cc) => {
                self.add_cycles(len);
                if let Some(c) = cc {
                    self.add_cycles(1);
                    self.cond(c);
                    self.open_if();
                }
                self.flush();
                self.i(I::LocalGet(CPU));
                self.i(I::LocalGet(CPU));
                self.i(I::Call(H_POP16));
                self.i(I::I32Store16(mem(PC, 1)));
                self.reload();
                self.add_cycles(1);
                self.leave();
                if cc.is_some() {
                    self.close();
                    true
                } else {
                    false
                }
            }
            Op::Reti => {
                self.add_cycles(len);
                self.flush();
                self.i(I::LocalGet(CPU));
                self.i(I::LocalGet(CPU));
                self.i(I::Call(H_POP16));
                self.i(I::I32Store16(mem(PC, 1)));
                self.reload();
                self.add_cycles(1);
                self.i(I::LocalGet(CPU));
                self.i(I::I32Const(1));
                self.i(I::I32Store8(mem(IME, 0)));
                self.i(I::LocalGet(CPU));
                self.i(I::I64Const(0));
                self.i(I::I64Store(mem(DEADLINE, 3)));
                self.leave();
                false
            }
            Op::Illegal(op) => {
                self.helper(
                    H_ILLEGAL,
                    &[I::I32Const(i32::from(a)), I::I32Const(i32::from(op))],
                );
                self.leave();
                false
            }
            op if self.inline(op, len) => true,
            _ => {
                let mut bytes = [0u8; 4];
                for (i, x) in bytes.iter_mut().enumerate().take(usize::from(insn.len)) {
                    *x = self.rom.byte(usize::from(at.0), a.wrapping_add(i as u16));
                }
                self.helper(
                    H_EXEC,
                    &[
                        I::I32Const(i32::from(a)),
                        I::I32Const(u32::from_le_bytes(bytes) as i32),
                    ],
                );
                true
            }
        }
    }
}

/// The module and its block starts: (bank << 16 | address, function index).
pub struct Output {
    pub module: Vec<u8>,
    pub entries: Vec<(u32, u32)>,
}

/// Compiles the code map into a module for the player.
pub fn compile(rom: &rc_gb::Rom<'_>, map: &CodeMap, inline_tables: &[Loc]) -> Output {
    let lay = layout(map, inline_tables);
    let mut by_func: BTreeMap<Loc, Vec<Loc>> = BTreeMap::new();
    for (&at, &f) in &lay.owner {
        by_func.entry(f).or_default().push(at);
    }
    let func_index: HashMap<u32, u32> = by_func
        .keys()
        .enumerate()
        .map(|(i, &f)| (key(f), HELPERS + i as u32))
        .collect();

    let mut types = TypeSection::new();
    let i32t = ValType::I32;
    // 0: the lifted function; then the helpers' types.
    types.ty().function([i32t, i32t], []);
    types.ty().function([i32t, i32t, i32t], []); // 1 exec, illegal
    types.ty().function([i32t, i32t], [i32t]); // 2 service, halt
    types.ty().function([i32t], [i32t]); // 3 pop16
    types.ty().function([i32t, i32t, i32t], [i32t]); // 4 cb_shift

    let mut imports = ImportSection::new();
    for (name, ty) in [
        ("exec", 1),
        ("service", 2),
        ("call", 0),
        ("halt", 2),
        ("push16", 0),
        ("pop16", 3),
        ("illegal", 1),
        ("read_slow", 2),
        ("write_slow", 1),
        ("cb_shift", 4),
    ] {
        imports.import("rc", name, EntityType::Function(ty));
    }
    imports.import(
        "env",
        "memory",
        EntityType::Memory(MemoryType {
            minimum: 1,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        }),
    );
    imports.import(
        "env",
        "table",
        EntityType::Table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: 0,
            maximum: None,
            shared: false,
        }),
    );
    imports.import(
        "env",
        "table_base",
        EntityType::Global(GlobalType {
            val_type: i32t,
            mutable: false,
            shared: false,
        }),
    );

    let mut funcs = FunctionSection::new();
    let mut code = CodeSection::new();
    for (&f, instrs) in &by_func {
        funcs.function(0);
        let starts: Vec<u16> = instrs
            .iter()
            .filter(|l| lay.blocks.contains(l))
            .map(|l| l.1)
            .collect();
        let cases: HashMap<u16, u32> = starts
            .iter()
            .enumerate()
            .map(|(i, &a)| (a, i as u32))
            .collect();
        let mut body = Body {
            ins: Vec::new(),
            extra: 0,
            to_loop: 0,
            lay: &lay,
            map,
            inline_tables,
            func: f,
            cases: &cases,
            func_index: &func_index,
            rom,
        };
        // pc = start; cycles = cpu.cycles
        body.i(I::LocalGet(1));
        body.i(I::LocalSet(PC_L));
        body.reload();
        let n = starts.len() as u32;
        body.i(I::Loop(BlockType::Empty));
        // block for the fallback, then one block per case (innermost first in the code).
        body.i(I::Block(BlockType::Empty)); // fallback
        for _ in 0..n {
            body.i(I::Block(BlockType::Empty));
        }
        // br_table over pc - min, dense; gaps and outsiders to the fallback.
        let min = starts.first().copied().unwrap_or(0);
        let max = starts.last().copied().unwrap_or(0);
        let span = u32::from(max - min) + 1;
        // Case k is closed by the (k+1)-th `end`: from inside all n blocks, branching to depth k
        // leaves block k, landing at case k's code. The fallback is depth n.
        let mut table: Vec<u32> = vec![n; span as usize];
        for (k, &a) in starts.iter().enumerate() {
            table[usize::from(a - min)] = k as u32;
        }
        body.i(I::LocalGet(PC_L));
        body.i(I::I32Const(i32::from(min)));
        body.i(I::I32Sub);
        body.i(I::BrTable(table.into(), n));
        // The cases in address order; after case k's `end` we are inside the blocks of cases
        // k+1..n-1, the fallback block and the loop.
        let mut k = 0u32;
        let mut open = false;
        let mut expected: Option<Loc> = None;
        for &at in instrs {
            if lay.blocks.contains(&at) {
                if open {
                    // Falls through into this case's code: the `end` below continues there.
                }
                body.i(I::End);
                body.to_loop = (n - k - 1) + 1;
                k += 1;
                open = true;
            } else if !open || expected != Some(at) {
                continue;
            }
            let falls = body.insn(at);
            let next = (at.0, at.1.wrapping_add(u16::from(map.code[&at].insn.len)));
            if falls {
                if lay.owner.get(&next) == Some(&f) && instrs.binary_search(&next).is_ok() {
                    expected = Some(next);
                    if !lay.blocks.contains(&next) {
                        continue;
                    }
                    // The next case begins: falling through its `end` reaches its code.
                } else {
                    body.set_pc(next.1);
                    body.leave();
                    open = false;
                    expected = None;
                }
            } else {
                open = false;
                expected = None;
            }
            let _ = open;
        }
        // The fallback: pc is no block start of this function.
        body.i(I::End);
        body.i(I::LocalGet(CPU));
        body.i(I::LocalGet(PC_L));
        body.i(I::I32Store16(mem(PC, 1)));
        body.leave();
        body.i(I::End); // loop
        body.i(I::End); // function
        let mut func =
            wasm_encoder::Function::new([(1, ValType::I32), (1, ValType::I64), (4, ValType::I32)]);
        for x in &body.ins {
            func.instruction(x);
        }
        code.function(&func);
    }

    let mut elements = ElementSection::new();
    let indices: Vec<u32> = (0..by_func.len() as u32).map(|i| HELPERS + i).collect();
    elements.active(
        Some(0),
        &ConstExpr::global_get(0),
        Elements::Functions(indices.into()),
    );

    let mut entries = Vec::new();
    let fidx: HashMap<Loc, u32> = by_func
        .keys()
        .enumerate()
        .map(|(i, &f)| (f, i as u32))
        .collect();
    for &b in &lay.blocks {
        if let Some(f) = lay.owner.get(&b) {
            entries.push((key(b), fidx[f]));
        }
    }
    let mut section = Vec::new();
    for &(k, i) in &entries {
        section.extend_from_slice(&k.to_le_bytes());
        section.extend_from_slice(&i.to_le_bytes());
    }

    let mut module = Module::new();
    module.section(&types);
    module.section(&imports);
    module.section(&funcs);
    module.section(&elements);
    module.section(&code);
    module.section(&CustomSection {
        name: "rc.entries".into(),
        data: section.into(),
    });
    Output {
        module: module.finish(),
        entries,
    }
}
