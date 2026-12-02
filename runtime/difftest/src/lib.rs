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

/// The test image the forms live in.
pub static ROM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/rom.bin"));

#[cfg(test)]
mod tests;
