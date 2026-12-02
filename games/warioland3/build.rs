// SPDX-License-Identifier: MIT
//! Includes the lifted code's table (`generated/warioland3/table.rs`) when `recomp lift` made it
//! and RC_NO_GENERATED is not set; without it the shell runs the interpreter.
use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(rc_lifted)");
    println!("cargo::rerun-if-env-changed=RC_NO_GENERATED");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = manifest.join("../../generated/warioland3");
    let table = dir.join("table.rs");
    println!("cargo::rerun-if-changed={}", table.display());
    if std::env::var_os("RC_NO_GENERATED").is_none() && table.is_file() {
        println!("cargo::rustc-cfg=rc_lifted");
        println!("cargo::rustc-env=RC_GENERATED={}", dir.display());
    }
}
