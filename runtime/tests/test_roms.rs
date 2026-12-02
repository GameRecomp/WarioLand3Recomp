// SPDX-License-Identifier: MIT
//! Public test ROMs run on the interpreter (fetched by `tools/test-roms` into `orig/test-roms/`,
//! never committed): `cargo test -p rc-runtime -- --ignored`.

use rc_runtime::{Machine, NoBattery};
use std::path::PathBuf;

fn rom(name: &str) -> Option<Vec<u8>> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../orig/test-roms")
        .join(name);
    match std::fs::read(&p) {
        Ok(b) => Some(b),
        Err(_) => {
            eprintln!("{} missing: run tools/test-roms", p.display());
            None
        }
    }
}

fn machine(bytes: &[u8]) -> Machine {
    let header = rc_gb::Header::parse(bytes).unwrap();
    Machine::new(
        bytes,
        header.ram_size,
        Box::new(rc_platform::null::Null::default()),
        Box::new(NoBattery),
    )
}

/// Blargg's ROMs print their result over the link cable, the newer ones also into cartridge RAM
/// (status at 0xA000, the signature DE B0 61, then the text).
fn report(m: &Machine) -> String {
    let sram = m.bus.sram();
    if sram.len() > 4 && sram[1..4] == [0xde, 0xb0, 0x61] && sram[0] != 0x80 {
        let text: Vec<u8> = sram[4..].iter().take_while(|&&b| b != 0).copied().collect();
        return String::from_utf8_lossy(&text).into_owned();
    }
    String::from_utf8_lossy(&m.bus.serial_out).into_owned()
}

fn blargg(name: &str, frames: u64) {
    let Some(bytes) = rom(name) else { return };
    let mut m = machine(&bytes);
    let mut out = String::new();
    for _ in 0..frames / 60 {
        m.run_interpreted_for(60);
        out = report(&m);
        if out.contains("Passed") || out.contains("Failed") {
            break;
        }
    }
    assert!(
        out.contains("Passed") && !out.contains("Failed"),
        "{name}:\n{out}"
    );
}

#[test]
#[ignore]
fn cpu_instrs() {
    blargg("cpu_instrs.gb", 60 * 120);
}

#[test]
#[ignore]
fn instr_timing() {
    blargg("instr_timing.gb", 60 * 10);
}

#[test]
#[ignore]
fn mem_timing() {
    blargg("mem_timing.gb", 60 * 10);
}

/// Subtests that still fail: APU corner cases (docs/RESEARCH.md, open). Any other failure, or one
/// of these passing, makes the test fail so the list stays true.
const CGB_SOUND_OPEN: [&str; 4] = ["03", "05", "09", "12"];

#[test]
#[ignore]
fn cgb_sound() {
    let Some(bytes) = rom("cgb_sound.gb") else {
        return;
    };
    let mut m = machine(&bytes);
    let mut out = String::new();
    for _ in 0..60 {
        m.run_interpreted_for(60);
        out = report(&m);
        if out.contains("Passed") || out.contains("Failed") {
            break;
        }
    }
    let results: Vec<(&str, bool)> = out
        .split_whitespace()
        .filter_map(|w| w.split_once(':'))
        .filter(|(n, _)| n.len() == 2 && n.bytes().all(|b| b.is_ascii_digit()))
        .map(|(n, r)| (n, r == "ok"))
        .collect();
    assert_eq!(results.len(), 12, "{out}");
    for (n, ok) in results {
        assert_eq!(ok, !CGB_SOUND_OPEN.contains(&n), "subtest {n}:\n{out}");
    }
}

#[test]
#[ignore]
fn halt_bug_on_screen() {
    // halt_bug prints its result only on the screen: checked by the picture's hash, which was
    // compared by eye ("Passed") on 2026-12-02.
    let Some(bytes) = rom("halt_bug.gb") else {
        return;
    };
    let mut m = machine(&bytes);
    m.run_interpreted_for(300);
    assert_eq!(picture_hash(&m), HALT_BUG_PASSED);
}

/// FNV-1a over the picture's pixels.
fn picture_hash(m: &Machine) -> u64 {
    m.bus
        .ppu
        .picture
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &p| {
            (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3)
        })
}

const HALT_BUG_PASSED: u64 = 11477829476324094234;
const CGB_ACID2_REFERENCE: u64 = 491039751687380444;

#[test]
#[ignore]
fn cgb_acid2() {
    // Identical, pixel for pixel, to the test's reference image (compared on 2026-12-02); the hash
    // keeps it so.
    let Some(bytes) = rom("cgb-acid2.gbc") else {
        return;
    };
    let mut m = machine(&bytes);
    m.run_interpreted_for(120);
    assert_eq!(picture_hash(&m), CGB_ACID2_REFERENCE);
}

/// Whether a mooneye test is meant for a CGB, by its name's suffix: none (any model), model names
/// (`-dmgABCmgb`, `-cgbABCDE`: one of them a cgb) or model letters (`-GS`, `-C`: C is cgb/agb).
fn mooneye_for_cgb(stem: &str) -> bool {
    let Some((_, suffix)) = stem.rsplit_once('-') else {
        return true;
    };
    if suffix
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase())
    {
        suffix.contains("cgb")
    } else if suffix.chars().all(|c| "GSCA".contains(c)) {
        suffix.contains('C')
    } else {
        true
    }
}

/// Mooneye's tests end with `ld b,b`, the registers holding Fibonacci numbers when they pass
/// (0x42 in each when they fail).
fn mooneye_passes(bytes: &[u8]) -> bool {
    let mut m = machine(bytes);
    m.run_interpreted_for(60 * 8);
    let c = &m.cpu;
    [c.b, c.c, c.d, c.e, c.h, c.l] == [3, 5, 8, 13, 21, 34]
}

/// Mooneye's tests that still fail (docs/RESEARCH.md, open). Any other failure, or one of these
/// passing, makes the test fail so the list stays true.
const MOONEYE_OPEN: &[&str] = &[
    // OAM DMA's start, in detail (the bus conflicts while it runs are not modelled).
    "acceptance/oam_dma_start",
    // Mode 3's length with objects, to the dot.
    "acceptance/ppu/intr_2_mode0_timing_sprites",
    // A CGB running a DMG cartridge (compatibility mode, its boot state and registers): the
    // machine runs every cartridge in CGB mode.
    "misc/bits/unused_hwio-C",
    "misc/boot_div-cgb0",
    "misc/boot_div-cgbABCDE",
    "misc/boot_hwio-C",
    "misc/boot_regs-cgb",
];

#[test]
#[ignore]
fn mooneye() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../orig/test-roms/mts");
    if !root.is_dir() {
        eprintln!("{} missing: run tools/test-roms", root.display());
        return;
    }
    let mut files = Vec::new();
    // The MBC tests only for MBC5, the game's.
    let mut dirs = vec![
        root.join("acceptance"),
        root.join("emulator-only/mbc5"),
        root.join("misc"),
    ];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "gb") {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut ran = 0;
    let mut wrong = Vec::new();
    for p in &files {
        let name = p.strip_prefix(&root).unwrap().with_extension("");
        let name = name.to_string_lossy().replace('\\', "/");
        let stem = name.rsplit('/').next().unwrap();
        if !mooneye_for_cgb(stem) {
            continue;
        }
        ran += 1;
        let passed = mooneye_passes(&std::fs::read(p).unwrap());
        let open = MOONEYE_OPEN.contains(&name.as_str());
        if std::env::var_os("RC_MOONEYE_ALL").is_some() {
            eprintln!("{} {name}", if passed { "pass" } else { "FAIL" });
        }
        if passed == open {
            wrong.push(format!(
                "{name}: {}",
                if passed {
                    "passes now (off the list)"
                } else {
                    "fails"
                }
            ));
        }
    }
    eprintln!(
        "mooneye: {ran} tests for the CGB, {} open",
        MOONEYE_OPEN.len()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// One mooneye test's screen as text (its font's tiles are numbered by ASCII):
/// `RC_MOONEYE=acceptance/ppu/intr_2_0_timing cargo test -p rc-runtime --test test_roms -- --ignored mooneye_screen --nocapture`.
#[test]
#[ignore]
fn mooneye_screen() {
    let Ok(name) = std::env::var("RC_MOONEYE") else {
        return;
    };
    let Some(bytes) = rom(&format!("mts/{name}.gb")) else {
        return;
    };
    let mut m = machine(&bytes);
    m.run_interpreted_for(60 * 8);
    for row in 0..18u16 {
        let line: String = (0..20u16)
            .map(|col| m.bus.peek(0x9800 + row * 32 + col))
            .map(|t| {
                if (0x20..0x7f).contains(&t) {
                    t as char
                } else {
                    ' '
                }
            })
            .collect();
        println!("{}", line.trim_end());
    }
}
