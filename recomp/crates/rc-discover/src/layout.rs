// SPDX-License-Identifier: MIT
//! A code map's functions and blocks, as every back end lifts them.
//!
//! Each instruction belongs to exactly one function: a function takes what its entry reaches by
//! falling through, branching and jumping (and the continuations of its calls) that no other
//! entry took first. Block starts are the entries, the map's leaders and whatever local flow
//! reaches across a break; every one is in the dispatch table.

use crate::{CodeMap, Loc};
use rc_sm83::{Flow, Insn};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub struct Layout {
    /// Who owns each instruction.
    pub owner: BTreeMap<Loc, Loc>,
    /// The function entries.
    pub functions: BTreeSet<Loc>,
    /// Every block start.
    pub blocks: BTreeSet<Loc>,
}

/// The locations control can reach from `at` without calling or leaving the function.
pub fn local_succ(map: &CodeMap, at: Loc, insn: &Insn, inline_tables: &[Loc]) -> Vec<Loc> {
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

pub fn layout(map: &CodeMap, inline_tables: &[Loc]) -> Layout {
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
    let mut blocks: BTreeSet<Loc> = functions.clone();
    blocks.extend(map.leaders.iter().filter(|l| map.code.contains_key(l)));
    for (&at, code) in &map.code {
        let insn = code.insn;
        let next = (at.0, at.1.wrapping_add(u16::from(insn.len)));
        if !matches!(insn.flow(), Flow::Next) && map.code.contains_key(&next) {
            blocks.insert(next);
        }
        for s in local_succ(map, at, &insn, inline_tables) {
            if owner.get(&s) != owner.get(&at) || !matches!(insn.flow(), Flow::Next) {
                blocks.insert(s);
            }
        }
    }
    Layout {
        owner,
        functions,
        blocks,
    }
}
