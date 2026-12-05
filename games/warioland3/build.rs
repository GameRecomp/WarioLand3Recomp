// SPDX-License-Identifier: MIT
//! Includes the lifted code's table (`generated/warioland3/table.rs`) when `recomp lift` made it
//! and RC_NO_GENERATED is not set; without it the shell runs the interpreter. On Windows with
//! the feature `exe-info`, the program's icon and version information (`build/windows.rs`); for
//! the Switch with `nro-info`, the icon tools/build-switch puts into the .nro (`build/switch.rs`);
//! on iOS and macOS clang's runtime library for SDL3 ([`apple_runtime`]).
use std::path::PathBuf;

#[cfg(feature = "exe-info")]
#[path = "build/windows.rs"]
mod windows;

#[cfg(feature = "nro-info")]
#[path = "build/switch.rs"]
mod switch;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(rc_lifted)");
    println!("cargo::rerun-if-env-changed=RC_NO_GENERATED");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    #[cfg(feature = "exe-info")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::resources(&manifest, &PathBuf::from(std::env::var("OUT_DIR").unwrap()));
    }
    #[cfg(feature = "nro-info")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("horizon") {
        switch::icon(&manifest, &PathBuf::from(std::env::var("OUT_DIR").unwrap()));
    }
    apple_runtime();
    let dir = manifest.join("../../generated/warioland3");
    let table = dir.join("table.rs");
    println!("cargo::rerun-if-changed={}", table.display());
    if std::env::var_os("RC_NO_GENERATED").is_none() && table.is_file() {
        println!("cargo::rustc-cfg=rc_lifted");
        println!("cargo::rustc-env=RC_GENERATED={}", dir.display());
        // A manifest changed since the lift (new seeds, hints): the lifted code is stale.
        let inputs = dir.join("lift-inputs.txt");
        let game_toml = manifest.join("game.toml");
        println!("cargo::rerun-if-changed={}", inputs.display());
        println!("cargo::rerun-if-changed={}", game_toml.display());
        let used = std::fs::read_to_string(&inputs).unwrap_or_default();
        let now = std::fs::read(&game_toml)
            .map(|b| sha256(&b))
            .unwrap_or_default();
        if !used.contains(&now) {
            println!(
                "cargo::warning=generated/warioland3 was lifted with another game.toml: run `recomp lift` again"
            );
        }
    }
}

/// iOS and macOS: clang's runtime library (`libclang_rt.ios.a` / `osx.a`), which Rust links
/// without (`-nodefaultlibs`) but SDL3's Objective-C needs for its `@available` checks
/// (`___isPlatformVersionAtLeast`). Found beside the compiler (`clang --print-resource-dir`).
fn apple_runtime() {
    let lib = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("ios") => "clang_rt.ios",
        Ok("macos") => "clang_rt.osx",
        _ => return,
    };
    let file = ["xcrun", "clang"].iter().find_map(|tool| {
        let mut cmd = std::process::Command::new(tool);
        if *tool == "xcrun" {
            cmd.arg("clang");
        }
        let out = cmd.arg("--print-resource-dir").output().ok()?;
        let dir = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
        let file = dir.join(format!("lib/darwin/lib{lib}.a"));
        file.is_file().then_some(file)
    });
    match file {
        // The program's link only (the library's rlib does not carry it).
        Some(file) => println!("cargo::rustc-link-arg-bins={}", file.display()),
        None => println!("cargo::warning=lib{lib}.a not found beside clang: SDL3 may not link"),
    }
}

/// SHA-256 in hex (FIPS 180-4), small enough for a build script without dependencies.
fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}
