// SPDX-License-Identifier: MIT
//! Which bank a bank-0 routine leaves mapped when it returns: its caller's (it switched nothing, or
//! switched and restored), fixed ones, or unknown.
//!
//! An abstract interpretation of the routine alone (callees by their own summaries, memoised):
//! - the mapped bank is `Caller`, a constant or unknown; a write to `0x2000..0x3000` sets it from A;
//! - A is tracked as a constant, as "the bank mapped" (a read of the game's bank shadow variable,
//!   named in the manifest), or unknown; `push af` / `pop af` carry it, which is how the game's
//!   trampolines save and restore the bank;
//! - the stack depth is tracked: a `ret` after the routine popped its own return address returns
//!   to its caller's caller and says nothing about the caller's continuation.
//!
//! Banked code never switches banks in this game (docs/RESEARCH.md), so only bank 0 is analysed.

use rc_sm83::{decode, Flow, Ind, Op, R16, R8};
use std::collections::{BTreeMap, BTreeSet};

/// What a call does to the mapped bank.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Some path returns with the caller's bank mapped.
    pub caller: bool,
    /// Banks some path returns with.
    pub banks: BTreeSet<u16>,
    /// Some path returns with a bank not known statically.
    pub unknown: bool,
}

impl Summary {
    pub fn unchanged() -> Summary {
        Summary {
            caller: true,
            ..Summary::default()
        }
    }

    fn add(&mut self, b: Bank) {
        match b {
            Bank::Caller => self.caller = true,
            Bank::Const(n) => {
                self.banks.insert(n);
            }
            Bank::Unknown => self.unknown = true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bank {
    Caller,
    Const(u16),
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AVal {
    Const(u8),
    /// The bank mapped at the routine's entry (read from the shadow variable then).
    CallerBank,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct St {
    a: AVal,
    bank: Bank,
    /// Pushes minus pops since the entry.
    depth: i32,
    /// What `push af` saved (A), innermost last; other pushes save `Unknown`.
    stack: Vec<AVal>,
}

pub struct Summaries<'a> {
    rom: &'a rc_gb::Rom<'a>,
    shadow: Option<u16>,
    inline_tables: &'a [(u16, u16)],
    memo: BTreeMap<u16, Summary>,
    in_progress: BTreeSet<u16>,
}

impl<'a> Summaries<'a> {
    pub fn new(
        rom: &'a rc_gb::Rom<'a>,
        shadow: Option<u16>,
        inline_tables: &'a [(u16, u16)],
    ) -> Self {
        Summaries {
            rom,
            shadow,
            inline_tables,
            memo: BTreeMap::new(),
            in_progress: BTreeSet::new(),
        }
    }

    /// The summary of the bank-0 routine at `entry`.
    pub fn of(&mut self, entry: u16) -> Summary {
        if entry >= 0x4000 {
            return Summary::unchanged();
        }
        if let Some(s) = self.memo.get(&entry) {
            return s.clone();
        }
        if !self.in_progress.insert(entry) {
            // Recursion: assume it switches nothing (the game's recursive routines do not).
            return Summary::unchanged();
        }
        let s = self.analyse(entry);
        self.in_progress.remove(&entry);
        self.memo.insert(entry, s.clone());
        s
    }

    fn analyse(&mut self, entry: u16) -> Summary {
        let mut out = Summary::default();
        let mut seen: BTreeMap<(u16, i32), St> = BTreeMap::new();
        let mut work = vec![(
            entry,
            St {
                a: AVal::Unknown,
                bank: Bank::Caller,
                depth: 0,
                stack: Vec::new(),
            },
        )];
        let mut steps = 0;
        while let Some((pc, mut st)) = work.pop() {
            steps += 1;
            if steps > 20_000 || pc >= 0x4000 {
                // Into banked code (a tail jump): it returns with the bank as it is now.
                if (0x4000..0x8000).contains(&pc) {
                    out.add(st.bank);
                } else {
                    out.unknown = true;
                }
                continue;
            }
            if let Some(old) = seen.get(&(pc, st.depth)) {
                if *old == st {
                    continue;
                }
                // Different states meet: widen to unknown values.
                st = St {
                    a: if old.a == st.a { st.a } else { AVal::Unknown },
                    bank: if old.bank == st.bank {
                        st.bank
                    } else {
                        Bank::Unknown
                    },
                    depth: st.depth,
                    stack: if old.stack == st.stack {
                        st.stack
                    } else {
                        vec![AVal::Unknown; st.stack.len()]
                    },
                };
                if seen.get(&(pc, st.depth)) == Some(&st) {
                    continue;
                }
            }
            seen.insert((pc, st.depth), st.clone());
            let bytes = [
                self.rom.byte(0, pc),
                self.rom.byte(0, pc.wrapping_add(1) & 0x3fff),
                self.rom.byte(0, pc.wrapping_add(2) & 0x3fff),
            ];
            let insn = decode(pc, &bytes);
            let next = pc.wrapping_add(u16::from(insn.len));
            let mut after = st.clone();
            match insn.op {
                Op::LdImm(R8::A, n) => after.a = AVal::Const(n),
                Op::Alu(rc_sm83::Alu::Xor, R8::A) => after.a = AVal::Const(0),
                Op::LoadA(Ind::Abs(nn)) if Some(nn) == self.shadow => {
                    after.a = match st.bank {
                        Bank::Caller => AVal::CallerBank,
                        Bank::Const(n) => AVal::Const(n as u8),
                        Bank::Unknown => AVal::Unknown,
                    };
                }
                Op::StoreA(Ind::Abs(nn)) if (0x2000..0x3000).contains(&nn) => {
                    after.bank = match st.a {
                        AVal::Const(n) => Bank::Const(u16::from(n)),
                        AVal::CallerBank => Bank::Caller,
                        AVal::Unknown => Bank::Unknown,
                    };
                }
                Op::Push(r) => {
                    after.depth += 1;
                    after
                        .stack
                        .push(if r == R16::AF { st.a } else { AVal::Unknown });
                }
                Op::Pop(r) => {
                    after.depth -= 1;
                    let v = after.stack.pop().unwrap_or(AVal::Unknown);
                    if r == R16::AF {
                        after.a = v;
                    }
                }
                Op::AddSpE(_) | Op::LdSpHl => {
                    // The stack moved in a way not followed: returns from here say nothing.
                    after.depth = i32::MIN / 2;
                }
                ref op if crate::writes_a(op) => after.a = AVal::Unknown,
                _ => {}
            }
            match insn.flow() {
                Flow::Next => work.push((next, after)),
                Flow::Jump(t) => work.push((t, after)),
                Flow::Branch(t) => {
                    work.push((t, after.clone()));
                    work.push((next, after));
                }
                Flow::Call { target, cond } => {
                    if cond {
                        work.push((next, after.clone()));
                    }
                    if self.inline_tables.contains(&(0, target)) {
                        // A table dispatch: its targets return to our caller with the bank
                        // unchanged as far as is known (they are summarised where they are walked).
                        if after.depth == 0 {
                            out.add(after.bank);
                        }
                        continue;
                    }
                    let callee = if target < 0x4000 {
                        self.of(target)
                    } else {
                        Summary::unchanged()
                    };
                    let mut a2 = after.clone();
                    a2.a = AVal::Unknown;
                    // Every way the callee can leave the bank continues separately.
                    if callee.caller {
                        work.push((next, a2.clone()));
                    }
                    for &b in &callee.banks {
                        let mut s = a2.clone();
                        s.bank = Bank::Const(b);
                        work.push((next, s));
                    }
                    if callee.unknown {
                        let mut s = a2.clone();
                        s.bank = Bank::Unknown;
                        work.push((next, s));
                    }
                }
                Flow::Return { cond } => {
                    if st.depth == 0 {
                        out.add(st.bank);
                    }
                    if cond {
                        work.push((next, after));
                    }
                }
                Flow::Indirect => out.unknown = true,
                Flow::Stop => {}
            }
        }
        out
    }
}
