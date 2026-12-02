// SPDX-License-Identifier: MIT
//! The code map of a banked cartridge.
//!
//! Code is keyed by (ROM bank, address): bank 0 (`0x0000..0x4000`) is bank 0 wherever it is
//! called from; code at `0x4000..0x8000` belongs to the bank mapped while it runs. The game only
//! switches banks from bank 0 (docs/RESEARCH.md), so banked code runs in the bank it was entered
//! with, and the bank a bank-0 routine sees is its caller's or one it switched to itself.
//!
//! [`discover`] walks the code from what is known for certain first, then from every entry it
//! finds:
//!
//! 1. the run traces: every instruction executed, every call and `jp hl` target;
//! 2. the reset and the vectors, the manifest's seeds;
//! 3. recursive descent: branches, jumps and calls followed; in bank 0 the value of A and the set
//!    of banks that can be mapped are tracked, so `ld a,n; ld ($2100),a; call $4xxx` resolves, and
//!    a bank-0 routine called from banked code calls back into its caller's bank;
//! 4. inline jump tables after calls to the manifest's dispatchers (`rst $28`), read until they
//!    run into known code, an impossible target, or their own first target.
//!
//! What cannot be resolved statically is kept as a dynamic site (the lifted code dispatches on the
//! mapped bank there); transfers into RAM are kept apart (the interpreter runs RAM code).
//! Instructions that would overlap known ones, illegal opcodes and the like are reported, never
//! guessed around. The result is deterministic (ordered maps only).

pub mod banks;
pub mod layout;
pub mod trace;

use rc_sm83::{decode, Alu, Flow, Ind, Insn, Op, R8};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
pub use trace::TraceData;

/// A code address: ROM bank (0 for bank 0) and the CPU address.
pub type Loc = (u16, u16);

pub fn fmt_loc((b, a): Loc) -> String {
    format!("{b:02x}:{a:04x}")
}

/// Hints from the manifest.
#[derive(Debug, Clone, Default)]
pub struct Hints {
    pub seeds: Vec<Loc>,
    /// Routines that jump through a table of addresses placed right after the call to them.
    pub inline_tables: Vec<Loc>,
    /// Places that are data, not code.
    pub data: Vec<Loc>,
    /// The variable in which the game keeps the bank it mapped (reading it gives the bank).
    pub bank_shadow: Option<u16>,
}

/// The banks that can be mapped at `0x4000` at a point in bank-0 code.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Banks {
    Unknown,
    Set(BTreeSet<u16>),
}

impl Banks {
    fn one(b: u16) -> Banks {
        Banks::Set([b].into())
    }

    fn merge(&self, o: &Banks) -> Banks {
        match (self, o) {
            (Banks::Set(a), Banks::Set(b)) => {
                let u: BTreeSet<u16> = a.union(b).copied().collect();
                if u.len() > 16 {
                    Banks::Unknown
                } else {
                    Banks::Set(u)
                }
            }
            _ => Banks::Unknown,
        }
    }
}

/// The banks mapped after a call to a routine with summary `sum`, from `before`.
fn apply(sum: &banks::Summary, before: &Banks) -> Banks {
    if sum.unknown {
        return Banks::Unknown;
    }
    let mut r = if sum.caller {
        before.clone()
    } else {
        Banks::Set(BTreeSet::new())
    };
    for &b in &sum.banks {
        r = r.merge(&Banks::one(b));
    }
    if r == Banks::Set(BTreeSet::new()) {
        // It never returns normally: whatever follows is reached otherwise, if at all.
        Banks::Unknown
    } else {
        r
    }
}

/// What the walk knows at an instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
struct State {
    a: Option<u8>,
    banks: Banks,
}

impl State {
    fn merge(&self, o: &State) -> State {
        State {
            a: if self.a == o.a { self.a } else { None },
            banks: self.banks.merge(&o.banks),
        }
    }
}

/// An instruction in the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Code {
    pub insn: Insn,
    /// A run trace saw it execute.
    pub executed: bool,
}

/// An inline jump table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Where the table starts (right after the call to the dispatcher).
    pub at: Loc,
    pub dispatcher: Loc,
    pub targets: Vec<Loc>,
}

/// A call or jump whose bank is not known statically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DynamicSite {
    pub site: Loc,
    pub target: u16,
}

#[derive(Debug, Default)]
pub struct CodeMap {
    pub code: BTreeMap<Loc, Code>,
    /// Function entries: call and `rst` targets, vectors, seeds, table and `jp hl` targets.
    pub entries: BTreeSet<Loc>,
    /// Block starts: entries, branch and jump targets, the instruction after a call or branch.
    pub leaders: BTreeSet<Loc>,
    pub tables: Vec<Table>,
    pub dynamic: BTreeSet<DynamicSite>,
    /// Transfers into RAM (`0x8000` and up): the source and the address.
    pub ram_transfers: BTreeSet<(Loc, u16)>,
    /// RAM addresses a trace saw executed.
    pub ram_code: BTreeSet<Loc>,
    /// Table bytes: never code.
    pub data: BTreeSet<Loc>,
    pub problems: Vec<String>,
}

struct Walker<'a> {
    rom: &'a rc_gb::Rom<'a>,
    hints: &'a Hints,
    map: CodeMap,
    states: BTreeMap<Loc, State>,
    /// (where to walk, the state there, the instruction or table that led there).
    work: Vec<(Loc, State, Option<Loc>)>,
    /// What led the current walk here (for problem reports).
    origin: Option<Loc>,
    sums: banks::Summaries<'a>,
    /// Tables end before these: code found there in an earlier round.
    stops: &'a BTreeSet<Loc>,
    /// Code that ran into table data in this round (the next round ends the table before it).
    collisions: std::cell::RefCell<BTreeSet<Loc>>,
    executed: &'a BTreeSet<Loc>,
}

pub(crate) fn writes_a(op: &Op) -> bool {
    match op {
        Op::Ld(R8::A, _) | Op::LdImm(R8::A, _) | Op::LoadA(_) | Op::Inc(R8::A) | Op::Dec(R8::A) => {
            true
        }
        Op::Alu(a, _) | Op::AluImm(a, _) => *a != Alu::Cp,
        Op::Rlca | Op::Rrca | Op::Rla | Op::Rra | Op::Daa | Op::Cpl => true,
        Op::Shift(_, R8::A) | Op::Res(_, R8::A) | Op::Set(_, R8::A) => true,
        Op::Pop(rc_sm83::R16::AF) => true,
        _ => false,
    }
}

impl<'a> Walker<'a> {
    fn bytes(&self, (bank, addr): Loc) -> [u8; 3] {
        let mut b = [0u8; 3];
        for (i, x) in b.iter_mut().enumerate() {
            let a = addr.wrapping_add(i as u16);
            if a < 0x8000 && (addr < 0x4000) == (a < 0x4000) {
                *x = self.rom.byte(usize::from(bank), a);
            }
        }
        b
    }

    /// The locations a transfer to `t` from `from` (with `st`) can reach.
    fn targets(&mut self, from: Loc, st: &State, t: u16) -> Vec<Loc> {
        match t {
            0x0000..=0x3fff => vec![(0, t)],
            0x4000..=0x7fff if from.0 != 0 => vec![(from.0, t)],
            0x4000..=0x7fff => match &st.banks {
                Banks::Set(s) => s.iter().map(|&b| (b, t)).collect(),
                Banks::Unknown => {
                    self.map.dynamic.insert(DynamicSite {
                        site: from,
                        target: t,
                    });
                    Vec::new()
                }
            },
            _ => {
                self.map.ram_transfers.insert((from, t));
                Vec::new()
            }
        }
    }

    fn push(&mut self, at: Loc, st: State, from: Option<Loc>) {
        self.work.push((at, st, from));
    }

    fn problem(&mut self, msg: String) {
        let from = match self.origin {
            Some(o) => format!(" (reached from {})", fmt_loc(o)),
            None => String::new(),
        };
        self.map.problems.push(format!("{msg}{from}"));
    }

    /// Whether an instruction of `len` bytes at `at` would overlap a known one or data.
    fn overlaps(&self, at: Loc, len: u8) -> Option<String> {
        if let Some((&p, c)) = self.map.code.range(..at).next_back() {
            if p.0 == at.0 && p.1.wrapping_add(u16::from(c.insn.len)) > at.1 {
                return Some(format!(
                    "{} would start inside the instruction at {}",
                    fmt_loc(at),
                    fmt_loc(p)
                ));
            }
        }
        for i in 0..u16::from(len) {
            let l = (at.0, at.1.wrapping_add(i));
            if i > 0 && self.map.code.contains_key(&l) {
                return Some(format!(
                    "{} would cover the instruction at {}",
                    fmt_loc(at),
                    fmt_loc(l)
                ));
            }
            if self.map.data.contains(&l) {
                self.collisions.borrow_mut().insert(at);
                return Some(format!(
                    "{} would cover table data at {}",
                    fmt_loc(at),
                    fmt_loc(l)
                ));
            }
        }
        None
    }

    /// Walks from `at` until control leaves linearly.
    fn walk(&mut self, mut at: Loc, mut st: State) {
        loop {
            if at.1 >= 0x8000 {
                return;
            }
            if self.hints.data.contains(&at) {
                self.map
                    .problems
                    .push(format!("{}: a path runs into data (manifest)", fmt_loc(at)));
                return;
            }
            // Already walked with this state (or a wider one)?
            if let Some(old) = self.states.get(&at) {
                let merged = old.merge(&st);
                if &merged == old {
                    return;
                }
                st = merged.clone();
                self.states.insert(at, merged);
            } else {
                self.states.insert(at, st.clone());
            }
            let insn = match self.map.code.get(&at) {
                Some(c) => c.insn,
                None => {
                    let insn = decode(at.1, &self.bytes(at));
                    if let Op::Illegal(op) = insn.op {
                        self.problem(format!(
                            "{}: illegal opcode {op:#04x} on a path",
                            fmt_loc(at)
                        ));
                        return;
                    }
                    if let Some(p) = self.overlaps(at, insn.len) {
                        self.problem(p);
                        return;
                    }
                    let executed = self.executed.contains(&at);
                    self.map.code.insert(at, Code { insn, executed });
                    insn
                }
            };
            let next = (at.0, at.1.wrapping_add(u16::from(insn.len)));
            if next.1 == 0x4000 || next.1 == 0x8000 {
                // Falling off the end of a bank: real code never does.
                if !matches!(
                    insn.flow(),
                    Flow::Jump(_) | Flow::Return { cond: false } | Flow::Indirect | Flow::Stop
                ) {
                    self.map
                        .problems
                        .push(format!("{}: falls off the end of its bank", fmt_loc(at)));
                }
            }

            // The state after the instruction.
            let mut after = st.clone();
            if writes_a(&insn.op) {
                after.a = None;
            }
            match insn.op {
                Op::LdImm(R8::A, n) => after.a = Some(n),
                Op::Alu(Alu::Xor, R8::A) => after.a = Some(0),
                Op::LoadA(Ind::Abs(nn)) if Some(nn) == self.hints.bank_shadow => {
                    after.a = match &st.banks {
                        Banks::Set(s) if s.len() == 1 => s.iter().next().map(|&b| b as u8),
                        _ => None,
                    };
                }
                Op::StoreA(Ind::Abs(nn)) if (0x2000..0x3000).contains(&nn) && at.0 == 0 => {
                    after.banks = match st.a {
                        Some(b) => Banks::one(u16::from(b)),
                        None => Banks::Unknown,
                    };
                }
                _ => {}
            }

            match insn.flow() {
                Flow::Next => {
                    at = next;
                    st = after;
                }
                Flow::Jump(t) => {
                    for l in self.targets(at, &after, t) {
                        self.map.leaders.insert(l);
                        self.push(l, after.clone(), Some(at));
                    }
                    return;
                }
                Flow::Branch(t) => {
                    for l in self.targets(at, &after, t) {
                        self.map.leaders.insert(l);
                        self.push(l, after.clone(), Some(at));
                    }
                    self.map.leaders.insert(next);
                    at = next;
                    st = after;
                }
                Flow::Call { target, .. } => {
                    let callee_state = State {
                        a: None,
                        banks: if at.0 != 0 {
                            Banks::one(at.0)
                        } else {
                            after.banks.clone()
                        },
                    };
                    let tables = self.hints.inline_tables.contains(&(0, target));
                    for l in self.targets(at, &after, target) {
                        self.map.entries.insert(l);
                        self.map.leaders.insert(l);
                        self.push(l, callee_state.clone(), Some(at));
                    }
                    if tables {
                        self.table(next, (0, target), &after);
                        return;
                    }
                    self.map.leaders.insert(next);
                    at = next;
                    // The callee may use A; what it leaves mapped is its summary's business.
                    let banks = if at.0 != 0 || target >= 0x4000 {
                        after.banks
                    } else {
                        let sum = self.sums.of(target);
                        apply(&sum, &after.banks)
                    };
                    st = State { a: None, banks };
                }
                Flow::Return { cond } => {
                    if !cond {
                        return;
                    }
                    self.map.leaders.insert(next);
                    at = next;
                    st = after;
                }
                Flow::Indirect | Flow::Stop => return,
            }
        }
    }

    /// Reads an inline table at `at` for `dispatcher`.
    fn table(&mut self, at: Loc, dispatcher: Loc, st: &State) {
        if self.map.tables.iter().any(|t| t.at == at) {
            return;
        }
        let region_end = if at.1 < 0x4000 { 0x4000 } else { 0x8000 };
        let mut targets = Vec::new();
        let mut pos = at.1;
        let mut first_after: Option<u16> = None;
        while targets.len() < 128 && u32::from(pos) + 2 <= region_end {
            let l = (at.0, pos);
            // Known code (from a trace or another walk) ends the table.
            let known = |x: Loc| {
                self.executed.contains(&x)
                    || self.map.code.contains_key(&x)
                    || self.map.leaders.contains(&x)
            };
            if pos != at.1 && (known(l) || known((at.0, pos + 1))) {
                break;
            }
            if self.stops.contains(&l) || self.stops.contains(&(at.0, pos + 1)) {
                break;
            }
            // No word may reach into the first target that lies after the table.
            if first_after.is_some_and(|f| pos + 2 > f) {
                break;
            }
            let lo = self.rom.byte(usize::from(at.0), pos);
            let hi = self.rom.byte(usize::from(at.0), pos + 1);
            let t = u16::from_le_bytes([lo, hi]);
            if !(0x0100..0x8000).contains(&t) {
                break;
            }
            let dest: Loc = if t < 0x4000 {
                (0, t)
            } else if at.0 != 0 {
                (at.0, t)
            } else {
                match &st.banks {
                    Banks::Set(s) if s.len() == 1 => (*s.iter().next().unwrap(), t),
                    _ => break,
                }
            };
            if matches!(decode(t, &self.bytes(dest)).op, Op::Illegal(_)) {
                break;
            }
            if dest.0 == at.0 && t > at.1 {
                first_after = Some(first_after.map_or(t, |f| f.min(t)));
            }
            self.map.data.insert(l);
            self.map.data.insert((at.0, pos + 1));
            targets.push(dest);
            pos += 2;
        }
        if targets.is_empty() {
            self.map.problems.push(format!(
                "{}: no table entries after a call to {}",
                fmt_loc(at),
                fmt_loc(dispatcher)
            ));
        }
        let callee_state = State {
            a: None,
            banks: if at.0 != 0 {
                Banks::one(at.0)
            } else {
                st.banks.clone()
            },
        };
        for &t in &targets {
            self.map.entries.insert(t);
            self.map.leaders.insert(t);
            self.push(t, callee_state.clone(), Some(at));
        }
        self.map.tables.push(Table {
            at,
            dispatcher,
            targets,
        });
    }

    fn run(&mut self) {
        while let Some((at, st, from)) = self.work.pop() {
            self.origin = from;
            self.walk(at, st);
        }
    }
}

/// Builds the code map of `rom` from the hints and the traces.
///
/// Where code turns out to start inside what was read as a table, the table ended earlier: the
/// map is made again with the table stopped there (and without whatever its extra entries led to),
/// up to eight rounds.
pub fn discover(rom: &rc_gb::Rom<'_>, hints: &Hints, traces: &TraceData) -> CodeMap {
    let mut stops = BTreeSet::new();
    for _ in 0..8 {
        let (map, collisions) = discover_once(rom, hints, traces, &stops);
        let before = stops.len();
        stops.extend(collisions);
        if stops.len() == before {
            return map;
        }
    }
    discover_once(rom, hints, traces, &stops).0
}

fn discover_once(
    rom: &rc_gb::Rom<'_>,
    hints: &Hints,
    traces: &TraceData,
    stops: &BTreeSet<Loc>,
) -> (CodeMap, BTreeSet<Loc>) {
    let mut w = Walker {
        rom,
        hints,
        map: CodeMap::default(),
        states: BTreeMap::new(),
        work: Vec::new(),
        origin: None,
        sums: banks::Summaries::new(rom, hints.bank_shadow, &hints.inline_tables),
        stops,
        collisions: Default::default(),
        executed: &traces.executed,
    };
    let unknown_bank = |l: Loc| State {
        a: None,
        banks: if l.0 != 0 {
            Banks::one(l.0)
        } else {
            Banks::Unknown
        },
    };
    for &l in &traces.executed {
        if l.1 >= 0x8000 {
            w.map.ram_code.insert(l);
        }
    }
    // 1. What ran, in order: instructions the traces saw are code for certain.
    let mut starts: Vec<Loc> = traces.entries.iter().copied().collect();
    starts.extend(traces.indirect.iter().map(|&(_, t)| t));
    starts.extend(traces.odd_returns.iter().map(|&(_, t)| t));
    for &l in &starts {
        if l.1 < 0x8000 {
            w.map.entries.insert(l);
            w.map.leaders.insert(l);
        }
    }
    let executed: Vec<Loc> = traces
        .executed
        .iter()
        .copied()
        .filter(|l| l.1 < 0x8000)
        .collect();
    // Executed instructions go into the map before any walk, so a path through data can never
    // claim their bytes first.
    for &l in &executed {
        let insn = decode(l.1, &w.bytes(l));
        w.map.code.insert(
            l,
            Code {
                insn,
                executed: true,
            },
        );
    }
    // Walk from the reset and the entries the traces saw first, so every instruction is reached
    // with what its callers know; only executed code those walks missed starts on its own.
    w.push(
        (0, 0x0100),
        State {
            a: None,
            banks: Banks::one(1),
        },
        None,
    );
    for &l in starts.iter().filter(|l| l.1 < 0x8000).rev() {
        w.push(l, unknown_bank(l), None);
    }
    w.run();
    for l in executed.iter().rev() {
        if !w.states.contains_key(l) {
            w.push(*l, unknown_bank(*l), None);
        }
    }
    w.run();
    // 2. Reset, vectors and seeds; 3. and 4. follow from the walk.
    w.push(
        (0, 0x0100),
        State {
            a: None,
            banks: Banks::one(1),
        },
        None,
    );
    w.map.entries.insert((0, 0x0100));
    for &s in &hints.seeds {
        w.map.entries.insert(s);
        w.map.leaders.insert(s);
        w.push(s, unknown_bank(s), None);
    }
    for v in [0x40u16, 0x48, 0x50, 0x58, 0x60] {
        if traces.entries.contains(&(0, v)) {
            w.push((0, v), unknown_bank((0, v)), None);
        }
    }
    w.run();
    let collisions = w.collisions.take();
    let mut map = w.map;
    map.leaders.extend(map.entries.iter().copied());
    map.problems.sort();
    map.problems.dedup();
    (map, collisions)
}

impl CodeMap {
    /// Bytes of code per bank: (static, executed by the traces).
    pub fn bytes_per_bank(&self) -> BTreeMap<u16, (usize, usize)> {
        let mut m: BTreeMap<u16, (usize, usize)> = BTreeMap::new();
        for (&(b, _), c) in &self.code {
            let e = m.entry(b).or_default();
            e.0 += usize::from(c.insn.len);
            if c.executed {
                e.1 += usize::from(c.insn.len);
            }
        }
        m
    }

    /// The coverage report: per bank, code found and code a trace executed; then the totals.
    pub fn report(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "bank  code bytes  executed  entries  dynamic sites");
        let mut entries: BTreeMap<u16, usize> = BTreeMap::new();
        for e in &self.entries {
            *entries.entry(e.0).or_default() += 1;
        }
        let mut dynamic: BTreeMap<u16, usize> = BTreeMap::new();
        for d in &self.dynamic {
            *dynamic.entry(d.site.0).or_default() += 1;
        }
        let (mut total, mut total_x) = (0, 0);
        for (b, (n, x)) in self.bytes_per_bank() {
            total += n;
            total_x += x;
            let _ = writeln!(
                s,
                "{b:4x}  {n:10}  {x:8}  {:7}  {:13}",
                entries.get(&b).copied().unwrap_or(0),
                dynamic.get(&b).copied().unwrap_or(0)
            );
        }
        let _ = writeln!(
            s,
            "total: {total} bytes of code in {} instructions ({total_x} executed by the traces), \
             {} entries, {} leaders, {} tables, {} dynamic sites, {} transfers into RAM, \
             {} RAM instructions executed, {} problems",
            self.code.len(),
            self.entries.len(),
            self.leaders.len(),
            self.tables.len(),
            self.dynamic.len(),
            self.ram_transfers.len(),
            self.ram_code.len(),
            self.problems.len()
        );
        s
    }

    /// The map as JSON (addresses as `"bb:aaaa"`), for inspection and for the lifter.
    pub fn to_json(&self) -> String {
        use serde_json::{json, Value};
        let l = |x: Loc| Value::String(fmt_loc(x));
        let code: Vec<Value> = self
            .code
            .iter()
            .map(|(&at, c)| json!([fmt_loc(at), c.insn.len, c.executed]))
            .collect();
        let v = json!({
            "format": 1,
            "code": code,
            "entries": self.entries.iter().map(|&e| l(e)).collect::<Vec<_>>(),
            "leaders": self.leaders.iter().map(|&e| l(e)).collect::<Vec<_>>(),
            "tables": self.tables.iter().map(|t| json!({
                "at": fmt_loc(t.at),
                "dispatcher": fmt_loc(t.dispatcher),
                "targets": t.targets.iter().map(|&x| l(x)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "dynamic": self.dynamic.iter().map(|d| json!([fmt_loc(d.site), format!("{:04x}", d.target)])).collect::<Vec<_>>(),
            "ram_transfers": self.ram_transfers.iter().map(|&(f, t)| json!([fmt_loc(f), format!("{t:04x}")])).collect::<Vec<_>>(),
            "problems": self.problems,
        });
        serde_json::to_string_pretty(&v).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
