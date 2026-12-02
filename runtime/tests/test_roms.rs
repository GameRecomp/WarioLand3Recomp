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
