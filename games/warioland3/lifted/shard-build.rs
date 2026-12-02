// SPDX-License-Identifier: MIT
//! Includes the shard's part of `generated/warioland3/` when it exists (and RC_NO_GENERATED is not
//! set); the crate is empty otherwise.
use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(rc_lifted)");
    println!("cargo::rerun-if-env-changed=RC_NO_GENERATED");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let shard = manifest
        .file_name()
        .unwrap()
        .to_string_lossy()
        .replace("shard", "");
    let dir = manifest.join("../../../../generated/warioland3");
    let file = dir.join(format!("shard_{shard}.rs"));
    println!("cargo::rerun-if-changed={}", file.display());
    if std::env::var_os("RC_NO_GENERATED").is_none() && file.is_file() {
        println!("cargo::rustc-cfg=rc_lifted");
        println!("cargo::rustc-env=RC_GENERATED={}", dir.display());
    }
}
