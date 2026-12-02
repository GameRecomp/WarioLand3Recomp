// SPDX-License-Identifier: MIT
//! Difftests: every SM83 instruction form, lifted by rc-emit-rust and interpreted by the runtime,
//! from the same random states; registers, flags, the cycle count, the deadline and memory must
//! agree. All Rust: the interpreter is the reference (and itself passes the CPU test ROMs).
#![allow(
    clippy::all,
    unused_mut,
    unused_variables,
    unreachable_code,
    non_snake_case
)]

include!(concat!(env!("OUT_DIR"), "/modules.rs"));
include!(concat!(env!("OUT_DIR"), "/forms.rs"));

/// The forms as native code for this machine (empty where Cranelift has no back end).
pub static NATIVE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/native.bin"));

/// The test image the forms live in.
pub static ROM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rom.bin"));

pub mod harness;

/// The forms as a WebAssembly code module (`rc-emit-wasm`), for the browser's difftest
/// (`tools/difftest-wasm.mjs`).
pub static WASM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/forms.wasm"));

#[cfg(target_family = "wasm")]
pub mod wasm;

#[cfg(test)]
mod tests;
