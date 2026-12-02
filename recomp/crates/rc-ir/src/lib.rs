// SPDX-License-Identifier: MIT
//! The intermediate representation between SM83 semantics and the three back ends (Rust,
//! Cranelift, WebAssembly).
//!
//! Planned (docs/PLAN.md, M3): one guest instruction becomes statements over 8- and 16-bit values
//! and a terminator. Memory accesses carry what is known statically about their address (a
//! constant in bank 0, in HRAM, an I/O register; or a dynamic one), so the back ends can access
//! the region directly instead of going through the bus. Every instruction carries its cycle
//! count; the back ends add it up per block and only flush it before I/O, calls and block ends.
