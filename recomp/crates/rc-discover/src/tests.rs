// SPDX-License-Identifier: MIT
//! Discovery on small images made here (no game data in the repository).

use super::*;

/// A 64 KiB image (4 banks) with `code` placed at the given addresses (bank, address).
fn image(parts: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut rom = vec![0xffu8; 0x10000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
    rom[0x147] = 0x19;
    rom[0x148] = 0x01;
    rom[0x149] = 0x00;
    for &(bank, addr, code) in parts {
        let off = if addr < 0x4000 {
            usize::from(addr)
        } else {
            usize::from(bank) * 0x4000 + usize::from(addr - 0x4000)
        };
        rom[off..off + code.len()].copy_from_slice(code);
    }
    rom
}

fn run(parts: &[(u16, u16, &[u8])], hints: &Hints, traces: &TraceData) -> CodeMap {
    let bytes = image(parts);
    let rom = rc_gb::Rom::new(&bytes).unwrap();
    discover(&rom, hints, traces)
}

#[test]
fn follows_a_constant_bank_switch_into_banked_code() {
    let main: &[u8] = &[
        0x3e, 0x03, // ld a,3
        0xea, 0x00, 0x21, // ld ($2100),a
        0xcd, 0x00, 0x40, // call $4000
        0x18, 0xfe, // jr $
    ];
    let banked: &[u8] = &[0x06, 0x01, 0xc9]; // ld b,1; ret
    let map = run(
        &[(0, 0x150, main), (3, 0x4000, banked)],
        &Hints::default(),
        &TraceData::default(),
    );
    assert!(map.entries.contains(&(3, 0x4000)), "{}", map.report());
    assert!(map.code.contains_key(&(3, 0x4002)));
    assert!(map.dynamic.is_empty());
    assert!(map.problems.is_empty(), "{:?}", map.problems);
}

#[test]
fn an_unknown_bank_is_a_dynamic_site() {
    let main: &[u8] = &[
        0xfa, 0x00, 0xc0, // ld a,($c000)
        0xea, 0x00, 0x21, // ld ($2100),a
        0xcd, 0x00, 0x40, // call $4000
        0x18, 0xfe,
    ];
    let map = run(
        &[(0, 0x150, main)],
        &Hints::default(),
        &TraceData::default(),
    );
    assert_eq!(
        map.dynamic.iter().next(),
        Some(&DynamicSite {
            site: (0, 0x156),
            target: 0x4000
        })
    );
}

#[test]
fn banked_code_calls_back_into_its_bank_through_bank_0() {
    // Bank 2 calls a bank-0 helper that calls $4010: that is bank 2's $4010.
    let banked: &[u8] = &[0xcd, 0x00, 0x02, 0xc9]; // call $0200; ret
    let callback: &[u8] = &[0x00, 0xc9]; // at $4010: nop; ret
    let helper: &[u8] = &[0xcd, 0x10, 0x40, 0xc9]; // call $4010; ret
    let main: &[u8] = &[0x3e, 0x02, 0xea, 0x00, 0x21, 0xcd, 0x00, 0x40, 0x18, 0xfe];
    let map = run(
        &[
            (0, 0x150, main),
            (0, 0x200, helper),
            (2, 0x4000, banked),
            (2, 0x4010, callback),
        ],
        &Hints::default(),
        &TraceData::default(),
    );
    assert!(map.entries.contains(&(2, 0x4010)), "{}", map.report());
}

#[test]
fn reads_an_inline_table_up_to_its_first_target() {
    let main: &[u8] = &[
        0xaf, // xor a
        0xef, // rst $28
        0x60, 0x01, // dw $0160
        0x64, 0x01, // dw $0164
        0x00, 0x00, // padding the table must not take ($0000 is no target)
    ];
    let dispatcher: &[u8] = &[0xe9]; // jp hl (enough for the decoder)
    let a: &[u8] = &[0x00, 0x00, 0x00, 0xc9];
    let b: &[u8] = &[0xc9];
    let hints = Hints {
        inline_tables: vec![(0, 0x28)],
        ..Hints::default()
    };
    let map = run(
        &[
            (0, 0x150, main),
            (0, 0x28, dispatcher),
            (0, 0x160, a),
            (0, 0x164, b),
        ],
        &hints,
        &TraceData::default(),
    );
    assert_eq!(map.tables.len(), 1);
    assert_eq!(map.tables[0].targets, vec![(0, 0x160), (0, 0x164)]);
    // The table is data, not code.
    assert!(!map.code.contains_key(&(0, 0x152)));
    assert!(map.problems.is_empty(), "{:?}", map.problems);
}

#[test]
fn traces_add_code_the_walk_cannot_reach() {
    let main: &[u8] = &[0xe9]; // jp hl
    let hidden: &[u8] = &[0x04, 0xc9]; // inc b; ret
    let mut t = TraceData::default();
    t.add_text("x 00:0150\nj 00:0150 > 01:4123\nx 01:4123\nx 01:4124\n")
        .unwrap();
    let map = run(
        &[(0, 0x150, main), (1, 0x4123, hidden)],
        &Hints::default(),
        &t,
    );
    assert!(map.entries.contains(&(1, 0x4123)));
    assert!(map.code[&(1, 0x4124)].executed);
}

#[test]
fn overlapping_code_is_reported() {
    // A jump into the middle of `ld a,$c9`.
    let main: &[u8] = &[0x3e, 0xc9, 0x18, 0xfd]; // ld a,$c9; jr $0151
    let map = run(
        &[(0, 0x150, main)],
        &Hints::default(),
        &TraceData::default(),
    );
    assert!(!map.problems.is_empty());
}

#[test]
fn a_table_ends_where_code_turns_out_to_start() {
    // The second word after rst $28 looks like a target ($0160) but is code a jump reaches.
    let main: &[u8] = &[
        0xaf, // xor a
        0xef, // rst $28
        0x70, 0x01, // dw $0170: the table's only entry
        0x60, // $0154: ld h,b  (read as the low byte of a second entry at first)
        0x01, 0x00, 0x00, // ld bc,$0000
        0xc9, // ret
    ];
    let jump_back: &[u8] = &[0xc3, 0x54, 0x01]; // $0170: jp $0154
    let lure: &[u8] = &[0xc9]; // $0160
    let hints = Hints {
        inline_tables: vec![(0, 0x28)],
        ..Hints::default()
    };
    let map = run(
        &[
            (0, 0x150, main),
            (0, 0x28, &[0xe9]),
            (0, 0x170, jump_back),
            (0, 0x160, lure),
        ],
        &hints,
        &TraceData::default(),
    );
    assert_eq!(map.tables[0].targets, vec![(0, 0x170)]);
    assert!(map.code.contains_key(&(0, 0x154)));
    assert!(!map.entries.contains(&(0, 0x160)));
    assert!(map.problems.is_empty(), "{:?}", map.problems);
}

#[test]
fn bank_summaries() {
    let restoring: &[u8] = &[
        0xfa, 0xff, 0xc5, // ld a,($c5ff)
        0xf5, // push af
        0x78, // ld a,b
        0xea, 0xff, 0xc5, // ld ($c5ff),a
        0xea, 0x00, 0x21, // ld ($2100),a
        0xcd, 0x00, 0x03, // call $0300
        0xf1, // pop af
        0xea, 0xff, 0xc5, // ld ($c5ff),a
        0xea, 0x00, 0x21, // ld ($2100),a
        0xc9, // ret
    ];
    let switching: &[u8] = &[0x3e, 0x0c, 0xea, 0x00, 0x20, 0xc9]; // ld a,$0c; ld ($2000),a; ret
                                                                  // Either switches (and returns normally) or drops its return address and returns past it.
    let guarded: &[u8] = &[
        0x20, 0x04, // jr nz,+4
        0xcd, 0x00, 0x03, // call $0300 (switching)
        0xc9, // ret
        0xe1, // pop hl
        0xc9, // ret (to the caller's caller)
    ];
    let bytes = image(&[
        (0, 0x200, restoring),
        (0, 0x300, switching),
        (0, 0x400, guarded),
    ]);
    let rom = rc_gb::Rom::new(&bytes).unwrap();
    let mut s = banks::Summaries::new(&rom, Some(0xc5ff), &[]);
    assert_eq!(s.of(0x200), banks::Summary::unchanged());
    assert_eq!(s.of(0x300).banks, [12].into());
    assert!(!s.of(0x300).caller);
    let g = s.of(0x400);
    assert_eq!((g.caller, g.unknown, g.banks), (false, false, [12].into()));
}

#[test]
fn the_map_is_deterministic() {
    let main: &[u8] = &[0x3e, 0x03, 0xea, 0x00, 0x21, 0xcd, 0x00, 0x40, 0x18, 0xfe];
    let banked: &[u8] = &[0x20, 0x01, 0x00, 0xc9];
    let parts = [(0, 0x150, main), (3, 0x4000, banked)];
    let a = run(&parts, &Hints::default(), &TraceData::default()).to_json();
    let b = run(&parts, &Hints::default(), &TraceData::default()).to_json();
    assert_eq!(a, b);
}

/// Prints the bank summaries of some routines of the player's dump (development aid).
#[test]
#[ignore]
fn print_summaries_of_the_dump() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let rom = rc_gb::Rom::new(&bytes).unwrap();
    let tables = [(0u16, 0x28u16)];
    let mut s = banks::Summaries::new(&rom, Some(0xc5ff), &tables);
    for a in std::env::var("RC_SUMMARIES").unwrap_or_default().split(',') {
        if let Ok(a) = u16::from_str_radix(a, 16) {
            println!("{a:04x}: {:?}", s.of(a));
        }
    }
}
