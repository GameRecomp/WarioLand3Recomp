// SPDX-License-Identifier: MIT
//! The SM83, the Game Boy's CPU: decoding.
//!
//! [`decode`] turns the bytes at an address into an [`Insn`]: its [`Op`] with operands, its
//! length, its cycle counts (machine cycles, branch not taken and taken) and how control leaves
//! it ([`Flow`]). The discovery, the lifter and the disassembler share it; the runtime's
//! interpreter has its own table of cycle counts, and a test holds the two to each other. The
//! semantics are the runtime's (`rc_abi::ops`, the interpreter, the back ends' inline code), held
//! together by the difftests (docs/PLAN.md, decision log: no IR).

use std::fmt;

/// 8-bit operands in the encoding's order: B, C, D, E, H, L, (HL), A.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum R8 {
    B,
    C,
    D,
    E,
    H,
    L,
    /// The byte at HL.
    Mhl,
    A,
}

impl R8 {
    pub fn from_index(i: u8) -> R8 {
        [R8::B, R8::C, R8::D, R8::E, R8::H, R8::L, R8::Mhl, R8::A][usize::from(i & 7)]
    }
}

/// Register pairs: BC, DE, HL and SP (or AF for `push`/`pop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum R16 {
    BC,
    DE,
    HL,
    SP,
    AF,
}

/// Branch conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cond {
    NZ,
    Z,
    NC,
    C,
}

/// The eight ALU operations on A.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Alu {
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Xor,
    Or,
    Cp,
}

/// The `CB` rotates and shifts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shift {
    Rlc,
    Rrc,
    Rl,
    Rr,
    Sla,
    Sra,
    Swap,
    Srl,
}

/// Memory operands of the `ld a,(..)` / `ld (..),a` forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ind {
    BC,
    DE,
    /// (HL), then HL + 1.
    HLInc,
    /// (HL), then HL - 1.
    HLDec,
    /// A 16-bit address.
    Abs(u16),
    /// 0xFF00 + n.
    High(u8),
    /// 0xFF00 + C.
    HighC,
}

/// An instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    Nop,
    Stop,
    Halt,
    Di,
    Ei,
    Ld(R8, R8),
    LdImm(R8, u8),
    LdImm16(R16, u16),
    /// `ld a,(ind)`.
    LoadA(Ind),
    /// `ld (ind),a`.
    StoreA(Ind),
    /// `ld (nn),sp`.
    StoreSp(u16),
    LdSpHl,
    /// `ld hl,sp+e`.
    LdHlSpE(i8),
    AddSpE(i8),
    Push(R16),
    Pop(R16),
    Inc(R8),
    Dec(R8),
    Inc16(R16),
    Dec16(R16),
    AddHl(R16),
    Alu(Alu, R8),
    AluImm(Alu, u8),
    Rlca,
    Rrca,
    Rla,
    Rra,
    Daa,
    Cpl,
    Scf,
    Ccf,
    Shift(Shift, R8),
    Bit(u8, R8),
    Res(u8, R8),
    Set(u8, R8),
    Jp(Option<Cond>, u16),
    JpHl,
    Jr(Option<Cond>, u16),
    Call(Option<Cond>, u16),
    Ret(Option<Cond>),
    Reti,
    Rst(u16),
    /// One of the eleven opcodes the SM83 lacks (the CPU locks up).
    Illegal(u8),
}

/// How control leaves an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// To the next instruction.
    Next,
    /// Always to the address.
    Jump(u16),
    /// To the address or the next instruction.
    Branch(u16),
    /// To the address, returning to the next instruction (`call`, `rst`; conditional or not).
    Call { target: u16, cond: bool },
    /// Through the stack (`ret`, `reti`; conditional `ret` also falls through).
    Return { cond: bool },
    /// To an address in HL (`jp hl`).
    Indirect,
    /// Nowhere (an illegal opcode).
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Insn {
    pub op: Op,
    pub len: u8,
    /// Machine cycles without a branch taken.
    pub cycles: u8,
    /// Machine cycles with the branch taken (equal to `cycles` when there is none).
    pub cycles_taken: u8,
}

const ALU: [Alu; 8] = [
    Alu::Add,
    Alu::Adc,
    Alu::Sub,
    Alu::Sbc,
    Alu::And,
    Alu::Xor,
    Alu::Or,
    Alu::Cp,
];
const SHIFT: [Shift; 8] = [
    Shift::Rlc,
    Shift::Rrc,
    Shift::Rl,
    Shift::Rr,
    Shift::Sla,
    Shift::Sra,
    Shift::Swap,
    Shift::Srl,
];
const COND: [Cond; 4] = [Cond::NZ, Cond::Z, Cond::NC, Cond::C];
const RR: [R16; 4] = [R16::BC, R16::DE, R16::HL, R16::SP];
const RR_STACK: [R16; 4] = [R16::BC, R16::DE, R16::HL, R16::AF];

/// Decodes the instruction at `pc` from `bytes` (the opcode and the two bytes after it; missing
/// bytes read as 0).
pub fn decode(pc: u16, bytes: &[u8]) -> Insn {
    let b = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let op = b(0);
    let n = b(1);
    let nn = u16::from_le_bytes([b(1), b(2)]);
    let rel = pc.wrapping_add(2).wrapping_add(n as i8 as u16);
    let y = (op >> 3) & 7;
    let z = op & 7;
    let p = usize::from((op >> 4) & 3);
    let r = R8::from_index;
    // (op, length, cycles, taken)
    let (o, len, cy, tk): (Op, u8, u8, u8) = match op {
        0x00 => (Op::Nop, 1, 1, 1),
        0x10 => (Op::Stop, 2, 1, 1),
        0x76 => (Op::Halt, 1, 1, 1),
        0xf3 => (Op::Di, 1, 1, 1),
        0xfb => (Op::Ei, 1, 1, 1),
        0x01 | 0x11 | 0x21 | 0x31 => (Op::LdImm16(RR[p], nn), 3, 3, 3),
        0x02 | 0x12 | 0x22 | 0x32 | 0x0a | 0x1a | 0x2a | 0x3a => {
            let ind = [Ind::BC, Ind::DE, Ind::HLInc, Ind::HLDec][p];
            let o = if op & 8 != 0 {
                Op::LoadA(ind)
            } else {
                Op::StoreA(ind)
            };
            (o, 1, 2, 2)
        }
        0x03 | 0x13 | 0x23 | 0x33 => (Op::Inc16(RR[p]), 1, 2, 2),
        0x0b | 0x1b | 0x2b | 0x3b => (Op::Dec16(RR[p]), 1, 2, 2),
        0x09 | 0x19 | 0x29 | 0x39 => (Op::AddHl(RR[p]), 1, 2, 2),
        _ if op < 0x40 && z == 4 => (Op::Inc(r(y)), 1, if y == 6 { 3 } else { 1 }, 0),
        _ if op < 0x40 && z == 5 => (Op::Dec(r(y)), 1, if y == 6 { 3 } else { 1 }, 0),
        _ if op < 0x40 && z == 6 => (Op::LdImm(r(y), n), 2, if y == 6 { 3 } else { 2 }, 0),
        0x07 => (Op::Rlca, 1, 1, 1),
        0x0f => (Op::Rrca, 1, 1, 1),
        0x17 => (Op::Rla, 1, 1, 1),
        0x1f => (Op::Rra, 1, 1, 1),
        0x27 => (Op::Daa, 1, 1, 1),
        0x2f => (Op::Cpl, 1, 1, 1),
        0x37 => (Op::Scf, 1, 1, 1),
        0x3f => (Op::Ccf, 1, 1, 1),
        0x08 => (Op::StoreSp(nn), 3, 5, 5),
        0x18 => (Op::Jr(None, rel), 2, 3, 3),
        0x20 | 0x28 | 0x30 | 0x38 => (Op::Jr(Some(COND[usize::from(y - 4)]), rel), 2, 2, 3),
        0x40..=0x7f => {
            let mem = y == 6 || z == 6;
            (Op::Ld(r(y), r(z)), 1, if mem { 2 } else { 1 }, 0)
        }
        0x80..=0xbf => (
            Op::Alu(ALU[usize::from(y)], r(z)),
            1,
            if z == 6 { 2 } else { 1 },
            0,
        ),
        0xc6 | 0xce | 0xd6 | 0xde | 0xe6 | 0xee | 0xf6 | 0xfe => {
            (Op::AluImm(ALU[usize::from(y)], n), 2, 2, 2)
        }
        0xc0 | 0xc8 | 0xd0 | 0xd8 => (Op::Ret(Some(COND[usize::from(y)])), 1, 2, 5),
        0xc9 => (Op::Ret(None), 1, 4, 4),
        0xd9 => (Op::Reti, 1, 4, 4),
        0xc2 | 0xca | 0xd2 | 0xda => (Op::Jp(Some(COND[usize::from(y)]), nn), 3, 3, 4),
        0xc3 => (Op::Jp(None, nn), 3, 4, 4),
        0xe9 => (Op::JpHl, 1, 1, 1),
        0xc4 | 0xcc | 0xd4 | 0xdc => (Op::Call(Some(COND[usize::from(y)]), nn), 3, 3, 6),
        0xcd => (Op::Call(None, nn), 3, 6, 6),
        0xc1 | 0xd1 | 0xe1 | 0xf1 => (Op::Pop(RR_STACK[p]), 1, 3, 3),
        0xc5 | 0xd5 | 0xe5 | 0xf5 => (Op::Push(RR_STACK[p]), 1, 4, 4),
        0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => {
            (Op::Rst(u16::from(op & 0x38)), 1, 4, 4)
        }
        0xe0 => (Op::StoreA(Ind::High(n)), 2, 3, 3),
        0xf0 => (Op::LoadA(Ind::High(n)), 2, 3, 3),
        0xe2 => (Op::StoreA(Ind::HighC), 1, 2, 2),
        0xf2 => (Op::LoadA(Ind::HighC), 1, 2, 2),
        0xea => (Op::StoreA(Ind::Abs(nn)), 3, 4, 4),
        0xfa => (Op::LoadA(Ind::Abs(nn)), 3, 4, 4),
        0xe8 => (Op::AddSpE(n as i8), 2, 4, 4),
        0xf8 => (Op::LdHlSpE(n as i8), 2, 3, 3),
        0xf9 => (Op::LdSpHl, 1, 2, 2),
        0xcb => {
            let ry = (n >> 3) & 7;
            let rz = r(n & 7);
            let mem = n & 7 == 6;
            let (o, cy) = match n >> 6 {
                0 => (
                    Op::Shift(SHIFT[usize::from(ry)], rz),
                    if mem { 4 } else { 2 },
                ),
                1 => (Op::Bit(ry, rz), if mem { 3 } else { 2 }),
                2 => (Op::Res(ry, rz), if mem { 4 } else { 2 }),
                _ => (Op::Set(ry, rz), if mem { 4 } else { 2 }),
            };
            (o, 2, cy, cy)
        }
        _ => (Op::Illegal(op), 1, 1, 1),
    };
    let tk = if tk == 0 { cy } else { tk };
    Insn {
        op: o,
        len,
        cycles: cy,
        cycles_taken: tk,
    }
}

impl Insn {
    /// How control leaves the instruction.
    pub fn flow(&self) -> Flow {
        match self.op {
            Op::Jp(None, t) | Op::Jr(None, t) => Flow::Jump(t),
            Op::Jp(Some(_), t) | Op::Jr(Some(_), t) => Flow::Branch(t),
            Op::Call(c, t) => Flow::Call {
                target: t,
                cond: c.is_some(),
            },
            Op::Rst(t) => Flow::Call {
                target: t,
                cond: false,
            },
            Op::Ret(c) => Flow::Return { cond: c.is_some() },
            Op::Reti => Flow::Return { cond: false },
            Op::JpHl => Flow::Indirect,
            Op::Illegal(_) => Flow::Stop,
            _ => Flow::Next,
        }
    }
}

impl fmt::Display for R8 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            R8::B => "b",
            R8::C => "c",
            R8::D => "d",
            R8::E => "e",
            R8::H => "h",
            R8::L => "l",
            R8::Mhl => "(hl)",
            R8::A => "a",
        };
        f.write_str(s)
    }
}

impl fmt::Display for R16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            R16::BC => "bc",
            R16::DE => "de",
            R16::HL => "hl",
            R16::SP => "sp",
            R16::AF => "af",
        };
        f.write_str(s)
    }
}

impl fmt::Display for Cond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Cond::NZ => "nz",
            Cond::Z => "z",
            Cond::NC => "nc",
            Cond::C => "c",
        })
    }
}

impl fmt::Display for Ind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ind::BC => f.write_str("(bc)"),
            Ind::DE => f.write_str("(de)"),
            Ind::HLInc => f.write_str("(hl+)"),
            Ind::HLDec => f.write_str("(hl-)"),
            Ind::Abs(a) => write!(f, "(${a:04x})"),
            Ind::High(n) => write!(f, "($ff{n:02x})"),
            Ind::HighC => f.write_str("($ff00+c)"),
        }
    }
}

impl fmt::Display for Op {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cc = |c: &Option<Cond>| c.map(|c| format!("{c},")).unwrap_or_default();
        match self {
            Op::Nop => f.write_str("nop"),
            Op::Stop => f.write_str("stop"),
            Op::Halt => f.write_str("halt"),
            Op::Di => f.write_str("di"),
            Op::Ei => f.write_str("ei"),
            Op::Ld(d, s) => write!(f, "ld {d},{s}"),
            Op::LdImm(d, n) => write!(f, "ld {d},${n:02x}"),
            Op::LdImm16(d, n) => write!(f, "ld {d},${n:04x}"),
            Op::LoadA(i) => match i {
                Ind::High(_) | Ind::HighC => write!(f, "ldh a,{i}"),
                _ => write!(f, "ld a,{i}"),
            },
            Op::StoreA(i) => match i {
                Ind::High(_) | Ind::HighC => write!(f, "ldh {i},a"),
                _ => write!(f, "ld {i},a"),
            },
            Op::StoreSp(a) => write!(f, "ld (${a:04x}),sp"),
            Op::LdSpHl => f.write_str("ld sp,hl"),
            Op::LdHlSpE(e) => write!(f, "ld hl,sp{e:+}"),
            Op::AddSpE(e) => write!(f, "add sp,{e}"),
            Op::Push(r) => write!(f, "push {r}"),
            Op::Pop(r) => write!(f, "pop {r}"),
            Op::Inc(r) => write!(f, "inc {r}"),
            Op::Dec(r) => write!(f, "dec {r}"),
            Op::Inc16(r) => write!(f, "inc {r}"),
            Op::Dec16(r) => write!(f, "dec {r}"),
            Op::AddHl(r) => write!(f, "add hl,{r}"),
            Op::Alu(a, r) => write!(f, "{}{r}", alu_name(*a)),
            Op::AluImm(a, n) => write!(f, "{}${n:02x}", alu_name(*a)),
            Op::Rlca => f.write_str("rlca"),
            Op::Rrca => f.write_str("rrca"),
            Op::Rla => f.write_str("rla"),
            Op::Rra => f.write_str("rra"),
            Op::Daa => f.write_str("daa"),
            Op::Cpl => f.write_str("cpl"),
            Op::Scf => f.write_str("scf"),
            Op::Ccf => f.write_str("ccf"),
            Op::Shift(s, r) => write!(f, "{} {r}", format!("{s:?}").to_lowercase()),
            Op::Bit(b, r) => write!(f, "bit {b},{r}"),
            Op::Res(b, r) => write!(f, "res {b},{r}"),
            Op::Set(b, r) => write!(f, "set {b},{r}"),
            Op::Jp(c, a) => write!(f, "jp {}${a:04x}", cc(c)),
            Op::JpHl => f.write_str("jp hl"),
            Op::Jr(c, a) => write!(f, "jr {}${a:04x}", cc(c)),
            Op::Call(c, a) => write!(f, "call {}${a:04x}", cc(c)),
            Op::Ret(Some(c)) => write!(f, "ret {c}"),
            Op::Ret(None) => f.write_str("ret"),
            Op::Reti => f.write_str("reti"),
            Op::Rst(a) => write!(f, "rst ${a:02x}"),
            Op::Illegal(o) => write!(f, "illegal ${o:02x}"),
        }
    }
}

fn alu_name(a: Alu) -> &'static str {
    match a {
        Alu::Add => "add a,",
        Alu::Adc => "adc a,",
        Alu::Sub => "sub ",
        Alu::Sbc => "sbc a,",
        Alu::And => "and ",
        Alu::Xor => "xor ",
        Alu::Or => "or ",
        Alu::Cp => "cp ",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        let d = |b: &[u8]| decode(0x100, b);
        assert_eq!(d(&[0xc3, 0x50, 0x01]).op, Op::Jp(None, 0x150));
        assert_eq!(d(&[0x18, 0xfe]).op, Op::Jr(None, 0x100));
        assert_eq!(d(&[0x20, 0x02]).flow(), Flow::Branch(0x104));
        assert_eq!(d(&[0xcb, 0x7e]).op, Op::Bit(7, R8::Mhl));
        assert_eq!(d(&[0xcb, 0x7e]).cycles, 3);
        assert_eq!(d(&[0xe0, 0x40]).op, Op::StoreA(Ind::High(0x40)));
        assert_eq!(d(&[0x36, 0x12]).cycles, 3);
        assert_eq!(d(&[0xc0]).cycles_taken, 5);
        assert_eq!(d(&[0xd3]).flow(), Flow::Stop);
        assert_eq!(format!("{}", d(&[0xfa, 0x34, 0x12]).op), "ld a,($1234)");
        assert_eq!(format!("{}", d(&[0x8e]).op), "adc a,(hl)");
    }

    #[test]
    fn every_opcode_has_a_length() {
        for op in 0..=255u8 {
            let i = decode(0, &[op, 0, 0]);
            assert!((1..=3).contains(&i.len), "{op:#04x}");
            assert!(i.cycles >= 1 && i.cycles_taken >= i.cycles, "{op:#04x}");
        }
    }
}
