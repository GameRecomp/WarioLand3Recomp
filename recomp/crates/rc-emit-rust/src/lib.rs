// SPDX-License-Identifier: MIT
//! Lifted code as Rust, for development builds.
//!
//! - **Functions**: one per entry of the code map. Each instruction belongs to exactly one: a
//!   function takes what its entry reaches by falling through, branching and jumping (and the
//!   continuations of its calls) that no other entry took first. A jump to code another function
//!   owns leaves through the dispatcher.
//! - **Blocks**: a function is `loop { match pc { ... } }` over its block starts; every block start
//!   is in the dispatch table, so the runtime can enter the code anywhere the guest's stack says.
//! - **Semantics**: each instruction as the interpreter performs it, cycle for cycle: the opcode
//!   and operand fetches count one machine cycle each, memory accesses go through `rc_abi::ops`
//!   (which counts theirs), internal cycles where the interpreter spends them. Before every
//!   instruction the deadline is compared, so interrupts land where they land interpreted.
//! - **Control flow**: `call` to lifted code is a host call followed by a check that the guest
//!   returned to the continuation; banked targets of bank-0 code, `jp hl`, jumps into other
//!   functions and returns set `pc` and return.
//! - **Shards**: the functions spread over a fixed number of crates by bank, balanced by size, so
//!   cargo builds them in parallel; calls between shards go through `extern "Rust"` declarations.
//!
//! The output is deterministic.

use rc_discover::{CodeMap, Loc};
use rc_sm83::{Cond, Flow, Ind, Insn, Op, R16, R8};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;

/// The number of shard crates (games/<id>/lifted/shardNN).
pub const SHARDS: usize = 8;

/// The generated files: (name, contents).
pub struct Output {
    pub files: Vec<(String, String)>,
    pub functions: usize,
    pub blocks: usize,
    pub instructions: usize,
}

fn fname((b, a): Loc) -> String {
    format!("f_{b:02x}_{a:04x}")
}

/// Who owns each instruction, and the function entries.
struct Partition {
    owner: BTreeMap<Loc, Loc>,
    functions: BTreeSet<Loc>,
}

/// The locations control can reach from `at` without calling or leaving the function.
fn local_succ(map: &CodeMap, at: Loc, insn: &Insn, inline_tables: &[Loc]) -> Vec<Loc> {
    let next = (at.0, at.1.wrapping_add(u16::from(insn.len)));
    let target = |t: u16| -> Option<Loc> {
        match t {
            0x0000..=0x3fff => Some((0, t)),
            // Banked targets are local only in banked code (bank-0 code runs under any bank).
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        }
    };
    let mut v = Vec::new();
    match insn.flow() {
        Flow::Next => v.push(next),
        Flow::Jump(t) => v.extend(target(t)),
        Flow::Branch(t) => {
            v.extend(target(t));
            v.push(next);
        }
        Flow::Call { target: t, .. } => {
            if !inline_tables.contains(&(0, t)) {
                v.push(next);
            }
        }
        Flow::Return { cond: true } => v.push(next),
        _ => {}
    }
    v.retain(|l| map.code.contains_key(l));
    v
}

fn partition(map: &CodeMap, inline_tables: &[Loc]) -> Partition {
    let mut owner: BTreeMap<Loc, Loc> = BTreeMap::new();
    let mut functions: BTreeSet<Loc> = BTreeSet::new();
    let claim = |entry: Loc, owner: &mut BTreeMap<Loc, Loc>| {
        let mut q = VecDeque::from([entry]);
        while let Some(at) = q.pop_front() {
            if owner.contains_key(&at) {
                continue;
            }
            owner.insert(at, entry);
            let insn = map.code[&at].insn;
            for s in local_succ(map, at, &insn, inline_tables) {
                if !owner.contains_key(&s) && !map.entries.contains(&s) {
                    q.push_back(s);
                }
            }
        }
    };
    for &e in &map.entries {
        if map.code.contains_key(&e) && !owner.contains_key(&e) {
            functions.insert(e);
            claim(e, &mut owner);
        }
    }
    // Code no entry reaches (only through a trace's middle, say): each piece its own function.
    let rest: Vec<Loc> = map
        .code
        .keys()
        .copied()
        .filter(|l| !owner.contains_key(l))
        .collect();
    for l in rest {
        if !owner.contains_key(&l) {
            functions.insert(l);
            claim(l, &mut owner);
        }
    }
    Partition { owner, functions }
}

fn reg(r: R8) -> &'static str {
    match r {
        R8::B => "c.b",
        R8::C => "c.c",
        R8::D => "c.d",
        R8::E => "c.e",
        R8::H => "c.h",
        R8::L => "c.l",
        R8::A => "c.a",
        R8::Mhl => unreachable!(),
    }
}

fn cond(c: Cond) -> &'static str {
    match c {
        Cond::NZ => "c.fz == 0",
        Cond::Z => "c.fz != 0",
        Cond::NC => "c.fc == 0",
        Cond::C => "c.fc != 0",
    }
}

/// Statements reading operand `r` into `let v`.
fn get(r: R8) -> String {
    match r {
        R8::Mhl => "let v = { let a = hl(c); rd(c, a) };".into(),
        r => format!("let v = {};", reg(r)),
    }
}

/// Statements writing `v` to operand `r`.
fn set(r: R8) -> String {
    match r {
        R8::Mhl => "{ let a = hl(c); wr(c, a, v); }".into(),
        r => format!("{} = v;", reg(r)),
    }
}

fn pair_get(r: R16) -> String {
    match r {
        R16::BC => "bc(c)".into(),
        R16::DE => "de(c)".into(),
        R16::HL => "hl(c)".into(),
        R16::SP => "c.sp".into(),
        R16::AF => "u16::from_be_bytes([c.a, c.f()])".into(),
    }
}

fn pair_set(r: R16, v: &str) -> String {
    match r {
        R16::BC => format!("set_bc(c, {v});"),
        R16::DE => format!("set_de(c, {v});"),
        R16::HL => format!("set_hl(c, {v});"),
        R16::SP => format!("c.sp = {v};"),
        R16::AF => format!("{{ let v: u16 = {v}; c.a = (v >> 8) as u8; c.set_f(v as u8); }}"),
    }
}

/// Where the emitter is.
struct Fx<'a> {
    map: &'a CodeMap,
    part: &'a Partition,
    func: Loc,
    blocks: &'a BTreeSet<Loc>,
    inline_tables: &'a [Loc],
    /// Functions of other shards this one calls.
    foreign: &'a mut BTreeSet<Loc>,
    shard_of: &'a BTreeMap<Loc, usize>,
    shard: usize,
}

impl Fx<'_> {
    /// Code that continues at `t` reached from `at` by a jump: a local block or leaving.
    fn goto(&self, at: Loc, t: u16) -> String {
        let l = match t {
            0x0000..=0x3fff => Some((0, t)),
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        };
        match l {
            Some(l) if self.part.owner.get(&l) == Some(&self.func) && self.blocks.contains(&l) => {
                format!("pc = {t:#06x}; continue;")
            }
            _ => format!("c.pc = {t:#06x}; return;"),
        }
    }

    /// A call to `t` from `at` whose return address is pushed already; then the continuation.
    fn call(&mut self, at: Loc, t: u16, next: u16) -> String {
        let l = match t {
            0x0000..=0x3fff => Some((0, t)),
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        };
        let callee = l.and_then(|l| self.part.owner.get(&l).map(|&o| (l, o)));
        let invoke = match callee {
            // The callee's block must be a block start of its function (entries always are).
            Some((l, f)) if self.map.code.contains_key(&l) => {
                if self.shard_of.get(&f) != Some(&self.shard) {
                    self.foreign.insert(f);
                }
                format!("{}(c, {t:#06x});", fname(f))
            }
            _ => format!("rc_call(c, {t:#06x});"),
        };
        let nl = (at.0, next);
        let cont = if self.inline_tables.contains(&(0, t)) || !self.map.code.contains_key(&nl) {
            // A table follows (or nothing known): never continue here.
            "return;".to_string()
        } else {
            format!(
                "if c.pc != {next:#06x} {{ return; }} {}",
                self.goto(at, next)
            )
        };
        format!("{invoke} {cont}")
    }

    /// One instruction.
    fn insn(&mut self, at: Loc, insn: &Insn) -> String {
        let a = at.1;
        let next = a.wrapping_add(u16::from(insn.len));
        let fetch = format!("c.cycles += {};", insn.len);
        let mut s =
            format!("if c.cycles >= c.deadline && !rc_service(c, {a:#06x}) {{ return; }} {fetch} ");
        let body = match insn.op {
            Op::Nop => String::new(),
            Op::Stop => "rc_stop(c);".into(),
            Op::Halt => format!("if !rc_halt(c, {next:#06x}) {{ return; }}"),
            Op::Di => "c.ime = 0; c.ime_delay = 0;".into(),
            Op::Ei => "c.ime_delay = 1; c.deadline = 0;".into(),
            Op::Ld(d, s_) => format!("{} {}", get(s_), set(d)),
            Op::LdImm(d, n) => format!("let v = {n:#04x}u8; {}", set(d)),
            Op::LdImm16(r, n) => pair_set(r, &format!("{n:#06x}")),
            Op::LoadA(ind) => match ind {
                Ind::BC => "let x = bc(c); c.a = rd(c, x);".into(),
                Ind::DE => "let x = de(c); c.a = rd(c, x);".into(),
                Ind::HLInc => "let x = hl(c); c.a = rd(c, x); set_hl(c, x.wrapping_add(1));".into(),
                Ind::HLDec => "let x = hl(c); c.a = rd(c, x); set_hl(c, x.wrapping_sub(1));".into(),
                Ind::Abs(nn) => format!("c.a = rd(c, {nn:#06x});"),
                Ind::High(n) => format!("c.a = rd(c, {:#06x});", 0xff00 | u16::from(n)),
                Ind::HighC => "let x = 0xff00 | u16::from(c.c); c.a = rd(c, x);".into(),
            },
            Op::StoreA(ind) => match ind {
                Ind::BC => "let x = bc(c); let v = c.a; wr(c, x, v);".into(),
                Ind::DE => "let x = de(c); let v = c.a; wr(c, x, v);".into(),
                Ind::HLInc => {
                    "let x = hl(c); let v = c.a; wr(c, x, v); set_hl(c, x.wrapping_add(1));".into()
                }
                Ind::HLDec => {
                    "let x = hl(c); let v = c.a; wr(c, x, v); set_hl(c, x.wrapping_sub(1));".into()
                }
                Ind::Abs(nn) => format!("let v = c.a; wr(c, {nn:#06x}, v);"),
                Ind::High(n) => format!("let v = c.a; wr(c, {:#06x}, v);", 0xff00 | u16::from(n)),
                Ind::HighC => "let x = 0xff00 | u16::from(c.c); let v = c.a; wr(c, x, v);".into(),
            },
            Op::StoreSp(nn) => format!(
                "let [lo, hi] = c.sp.to_le_bytes(); wr(c, {nn:#06x}, lo); wr(c, {:#06x}, hi);",
                nn.wrapping_add(1)
            ),
            Op::LdSpHl => "c.cycles += 1; c.sp = hl(c);".into(),
            Op::LdHlSpE(e) => format!(
                "c.cycles += 1; let v = sp_plus(c, {:#04x}); set_hl(c, v);",
                e as u8
            ),
            Op::AddSpE(e) => format!("c.cycles += 2; c.sp = sp_plus(c, {:#04x});", e as u8),
            Op::Push(r) => format!("c.cycles += 1; let v = {}; push16(c, v);", pair_get(r)),
            Op::Pop(r) => format!("let v = pop16(c); {}", pair_set(r, "v")),
            Op::Inc(r) => format!("{} let v = inc8(c, v); {}", get(r), set(r)),
            Op::Dec(r) => format!("{} let v = dec8(c, v); {}", get(r), set(r)),
            Op::Inc16(r) => format!(
                "c.cycles += 1; let v = {}.wrapping_add(1); {}",
                pair_get(r),
                pair_set(r, "v")
            ),
            Op::Dec16(r) => format!(
                "c.cycles += 1; let v = {}.wrapping_sub(1); {}",
                pair_get(r),
                pair_set(r, "v")
            ),
            Op::AddHl(r) => format!("c.cycles += 1; let v = {}; add_hl(c, v);", pair_get(r)),
            Op::Alu(op, r) => format!("{} alu(c, {}, v);", get(r), op as u8),
            Op::AluImm(op, n) => format!("alu(c, {}, {n:#04x});", op as u8),
            Op::Rlca => "rot_a(c, 0);".into(),
            Op::Rrca => "rot_a(c, 1);".into(),
            Op::Rla => "rot_a(c, 2);".into(),
            Op::Rra => "rot_a(c, 3);".into(),
            Op::Daa => "daa(c);".into(),
            Op::Cpl => "cpl(c);".into(),
            Op::Scf => "scf(c);".into(),
            Op::Ccf => "ccf(c);".into(),
            Op::Shift(sh, r) => format!(
                "{} let v = cb_shift(c, {}, v); {}",
                get(r),
                sh as u8,
                set(r)
            ),
            Op::Bit(b, r) => format!("{} bit(c, {b}, v);", get(r)),
            Op::Res(b, r) => format!("{} let v = v & !{:#04x}u8; {}", get(r), 1u8 << b, set(r)),
            Op::Set(b, r) => format!("{} let v = v | {:#04x}u8; {}", get(r), 1u8 << b, set(r)),
            Op::Jp(None, t) => format!("c.cycles += 1; {}", self.goto(at, t)),
            Op::Jp(Some(cc), t) => {
                format!("if {} {{ c.cycles += 1; {} }}", cond(cc), self.goto(at, t))
            }
            Op::Jr(None, t) => format!("c.cycles += 1; {}", self.goto(at, t)),
            Op::Jr(Some(cc), t) => {
                format!("if {} {{ c.cycles += 1; {} }}", cond(cc), self.goto(at, t))
            }
            Op::JpHl => "c.pc = hl(c); return;".into(),
            Op::Call(cc, t) => {
                let call = self.call(at, t, next);
                let body = format!("c.cycles += 1; push16(c, {next:#06x}); {call}");
                match cc {
                    None => body,
                    Some(cc) => format!("if {} {{ {body} }}", cond(cc)),
                }
            }
            Op::Rst(t) => {
                let call = self.call(at, t, next);
                format!("c.cycles += 1; push16(c, {next:#06x}); {call}")
            }
            Op::Ret(None) => "c.pc = pop16(c); c.cycles += 1; return;".into(),
            Op::Ret(Some(cc)) => format!(
                "c.cycles += 1; if {} {{ c.pc = pop16(c); c.cycles += 1; return; }}",
                cond(cc)
            ),
            Op::Reti => "c.pc = pop16(c); c.cycles += 1; c.ime = 1; c.deadline = 0; return;".into(),
            Op::Illegal(op) => format!("rc_illegal(c, {a:#06x}, {op:#04x}); return;"),
        };
        s.push_str(&body);
        s
    }
}

/// Lifts the code map: the shard files, the declarations and the dispatch table.
pub fn emit(map: &CodeMap, inline_tables: &[Loc], header: &str) -> Output {
    let part = partition(map, inline_tables);

    // Block starts: entries, the map's leaders, and what local flow reaches across a break.
    let mut blocks: BTreeSet<Loc> = part.functions.clone();
    blocks.extend(map.leaders.iter().filter(|l| map.code.contains_key(l)));
    for (&at, code) in &map.code {
        let insn = code.insn;
        let next = (at.0, at.1.wrapping_add(u16::from(insn.len)));
        if !matches!(insn.flow(), Flow::Next) && map.code.contains_key(&next) {
            blocks.insert(next);
        }
        for s in local_succ(map, at, &insn, inline_tables) {
            if part.owner.get(&s) != part.owner.get(&at) {
                blocks.insert(s);
            }
            if !matches!(insn.flow(), Flow::Next) {
                blocks.insert(s);
            }
        }
    }

    // Shards by bank, balanced by size.
    let mut bank_size: BTreeMap<u16, usize> = BTreeMap::new();
    for (&at, c) in &map.code {
        *bank_size.entry(at.0).or_default() += usize::from(c.insn.len);
    }
    let mut banks: Vec<(u16, usize)> = bank_size.into_iter().collect();
    banks.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut load = [0usize; SHARDS];
    let mut bank_shard: BTreeMap<u16, usize> = BTreeMap::new();
    for (b, n) in banks {
        let i = (0..SHARDS).min_by_key(|&i| (load[i], i)).unwrap_or(0);
        load[i] += n;
        bank_shard.insert(b, i);
    }
    let shard_of: BTreeMap<Loc, usize> = part
        .functions
        .iter()
        .map(|&f| (f, bank_shard.get(&f.0).copied().unwrap_or(0)))
        .collect();

    // Each function's instructions in address order.
    let mut by_func: BTreeMap<Loc, Vec<Loc>> = BTreeMap::new();
    for (&at, &f) in &part.owner {
        by_func.entry(f).or_default().push(at);
    }

    let mut files = Vec::new();
    for shard in 0..SHARDS {
        let mut body = String::new();
        let mut foreign: BTreeSet<Loc> = BTreeSet::new();
        for (&f, instrs) in &by_func {
            if shard_of[&f] != shard {
                continue;
            }
            let _ = writeln!(
                body,
                "#[no_mangle]\n#[allow(unreachable_code, unused_variables)]"
            );
            let _ = writeln!(body, "pub fn {}(c: &mut Cpu, start: u16) {{", fname(f));
            let _ = writeln!(
                body,
                "    let mut pc = start;\n    loop {{\n        match pc {{"
            );
            let mut fx = Fx {
                map,
                part: &part,
                func: f,
                blocks: &blocks,
                inline_tables,
                foreign: &mut foreign,
                shard_of: &shard_of,
                shard,
            };
            let mut open = false;
            let mut expected: Option<Loc> = None;
            for &at in instrs {
                let starts_block = blocks.contains(&at) || expected != Some(at);
                if starts_block {
                    if open {
                        // Falls through into the next block.
                        if let Some(e) = expected {
                            let _ = writeln!(body, "                pc = {:#06x}; continue;", e.1);
                        }
                        let _ = writeln!(body, "            }}");
                    }
                    let _ = writeln!(body, "            {:#06x} => {{", at.1);
                    open = true;
                }
                let code = map.code[&at];
                let _ = writeln!(
                    body,
                    "                // {} {}",
                    rc_discover::fmt_loc(at),
                    code.insn.op
                );
                let _ = writeln!(body, "                {}", fx.insn(at, &code.insn));
                expected = match code.insn.flow() {
                    Flow::Next | Flow::Branch(_) | Flow::Return { cond: true } => {
                        Some((at.0, at.1.wrapping_add(u16::from(code.insn.len))))
                    }
                    Flow::Call { target, .. } if !inline_tables.contains(&(0, target)) => {
                        Some((at.0, at.1.wrapping_add(u16::from(code.insn.len))))
                    }
                    _ => None,
                };
                // A fall-through into code this function does not own (or that is not code).
                if let Some(e) = expected {
                    let local = part.owner.get(&e) == Some(&f);
                    if !local {
                        let _ = writeln!(body, "                c.pc = {:#06x}; return;", e.1);
                        expected = None;
                    }
                }
            }
            if open {
                if let Some(e) = expected {
                    let _ = writeln!(body, "                pc = {:#06x}; continue;", e.1);
                }
                let _ = writeln!(body, "            }}");
            }
            let _ = writeln!(body, "            _ => {{ c.pc = pc; return; }}");
            let _ = writeln!(body, "        }}\n    }}\n}}\n");
        }
        let mut text = format!(
            "// {header}\n// Lifted code, shard {shard}. Generated by rc-emit-rust: do not edit, never commit.\n\
             #[allow(unused_imports)]\nuse rc_abi::ops::*;\n#[allow(unused_imports)]\nuse rc_abi::Cpu;\n\n"
        );
        if !foreign.is_empty() {
            text.push_str("unsafe extern \"Rust\" {\n");
            for f in &foreign {
                let _ = writeln!(text, "    safe fn {}(c: &mut Cpu, start: u16);", fname(*f));
            }
            text.push_str("}\n\n");
        }
        text.push_str(&body);
        files.push((format!("shard_{shard:02}.rs"), text));
    }

    // The table: every block start to its function.
    let mut decls = format!(
        "// {header}\n// Generated by rc-emit-rust: do not edit, never commit.\nunsafe extern \"Rust\" {{\n"
    );
    for &f in &part.functions {
        let _ = writeln!(
            decls,
            "    safe fn {}(c: &mut rc_abi::Cpu, start: u16);",
            fname(f)
        );
    }
    decls.push_str("}\n\n/// (bank, address, function) for every block start.\npub static ENTRIES: &[(u16, u16, rc_abi::LiftedFn)] = &[\n");
    for &b in &blocks {
        if let Some(&f) = part.owner.get(&b) {
            let _ = writeln!(decls, "    ({:#04x}, {:#06x}, {}),", b.0, b.1, fname(f));
        }
    }
    decls.push_str("];\n");
    files.push(("table.rs".into(), decls));

    Output {
        files,
        functions: part.functions.len(),
        blocks: blocks.len(),
        instructions: map.code.len(),
    }
}
