// SPDX-License-Identifier: MIT
//! Empty for now: the three back ends (Rust, Cranelift, WebAssembly) emit straight from
//! `rc-sm83`'s decoded instructions (docs/PLAN.md, decision log "No IR after all").
//!
//! Kept for block-level optimisations should a slower target need them (M5): one guest
//! instruction would become statements over 8- and 16-bit values
//! and a terminator. Memory accesses carry what is known statically about their address (a
//! constant in bank 0, in HRAM, an I/O register; or a dynamic one), so the back ends can access
//! the region directly instead of going through the bus. Every instruction carries its cycle
//! count; the back ends add it up per block and only flush it before I/O, calls and block ends.
