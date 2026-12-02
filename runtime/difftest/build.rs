// SPDX-License-Identifier: MIT
//! Builds a 32 KiB test image holding every SM83 instruction form once (bank 0, from 0x0200, four
//! bytes apart), a code map with each as its own entry, and lifts it with rc-emit-rust into
//! OUT_DIR. The tests run each form lifted and interpreted.
use std::fmt::Write as _;
use std::path::PathBuf;

/// The operand bytes used for an opcode: addresses in WRAM for loads and stores, a target that
/// is not lifted for jumps and calls, HRAM for `ldh`, a negative offset for `add sp`.
fn operands(op: u8) -> [u8; 2] {
    match op {
        0x08 | 0xea | 0xfa => [0x23, 0xc1],
        0xc2 | 0xc3 | 0xca | 0xd2 | 0xda | 0xc4 | 0xcc | 0xcd | 0xd4 | 0xdc => [0x34, 0x12],
        0xe0 | 0xf0 => [0x85, 0x00],
        0xe8 | 0xf8 => [0xf3, 0x00],
        0x18 | 0x20 | 0x28 | 0x30 | 0x38 => [0x05, 0x00],
        _ => [0x5a, 0xc3],
    }
}

fn main() {
    // For wasm32 (tools/difftest-wasm.mjs puts the forms' code module into the function table).
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|f| f == "wasm") {
        for arg in ["--export-table", "--growable-table"] {
            println!("cargo:rustc-cdylib-link-arg={arg}");
        }
    }
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
    rom[0x104..0x134].copy_from_slice(&rc_gb::LOGO);
    rom[0x143] = 0xc0;
    rom[0x147] = 0x00;
    rom[0x148] = 0x00;
    rom[0x149] = 0x02;
    rom[0x14d] = rc_gb::header_checksum(&rom);

    let mut forms: Vec<(u16, Vec<u8>)> = Vec::new();
    let mut at = 0x0200u16;
    let mut add = |bytes: Vec<u8>, rom: &mut Vec<u8>| {
        rom[usize::from(at)..usize::from(at) + bytes.len()].copy_from_slice(&bytes);
        forms.push((at, bytes));
        at += 4;
    };
    for op in 0..=255u8 {
        let insn = rc_sm83::decode(0, &[op, 0, 0]);
        if op == 0xcb
            || matches!(
                insn.op,
                rc_sm83::Op::Illegal(_) | rc_sm83::Op::Halt | rc_sm83::Op::Stop
            )
        {
            continue;
        }
        let [a, b] = operands(op);
        let bytes = [op, a, b][..usize::from(insn.len)].to_vec();
        add(bytes, &mut rom);
    }
    for x in 0..=255u8 {
        add(vec![0xcb, x], &mut rom);
    }

    let mut map = rc_discover::CodeMap::default();
    for (a, bytes) in &forms {
        let insn = rc_sm83::decode(*a, bytes);
        map.code.insert(
            (0, *a),
            rc_discover::Code {
                insn,
                executed: false,
            },
        );
        map.entries.insert((0, *a));
        map.leaders.insert((0, *a));
    }
    let out = rc_emit_rust::emit(&map, &[], "difftest");
    // The same, as native code for the machine the tests run on (Cranelift).
    let image = rc_gb::Rom::new(&rom).unwrap();
    let native = match rc_emit_native::Target::host() {
        Some(t) => rc_emit_native::compile(&image, &map, &[], t).unwrap(),
        None => Vec::new(),
    };

    let dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let mut modules = String::new();
    for (name, text) in &out.files {
        std::fs::write(dir.join(name), text).unwrap();
        let m = name.trim_end_matches(".rs");
        let _ = writeln!(
            modules,
            "mod {m} {{ include!(concat!(env!(\"OUT_DIR\"), \"/{name}\")); }}"
        );
    }
    let _ = writeln!(modules, "pub use table::ENTRIES;");
    std::fs::write(dir.join("modules.rs"), modules).unwrap();
    std::fs::write(dir.join("rom.bin"), &rom).unwrap();
    std::fs::write(dir.join("native.bin"), &native).unwrap();
    // And as a WebAssembly code module, for the browser's difftest.
    let wasm = rc_emit_wasm::compile(&image, &map, &[]);
    std::fs::write(dir.join("forms.wasm"), &wasm.module).unwrap();
    let mut list = String::from("pub static FORMS: &[(u16, &[u8])] = &[\n");
    for (a, bytes) in &forms {
        let _ = writeln!(list, "    ({a:#06x}, &{bytes:?}),");
    }
    list.push_str("];\n");
    std::fs::write(dir.join("forms.rs"), list).unwrap();
    println!("cargo::rerun-if-changed=build.rs");
}
