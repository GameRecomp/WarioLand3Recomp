// SPDX-License-Identifier: MIT
//! The SM83, the Game Boy's CPU (a Z80 relative without IX/IY, shadow registers or the
//! `ED`/`DD`/`FD` prefixes, with `ldh`, `swap`, `stop` and its own flags): decoding and semantics.
//!
//! Planned (docs/PLAN.md, M2/M3):
//! - `decode`: one instruction at (bank, address): its form, length, operands, and cycle counts
//!   (taken and not taken, in machine cycles), from a table for the 256 opcodes and the 256 `CB`
//!   ones. Shared by the discovery, the lifter and the runtime's interpreter.
//! - `sem`: each form as [`rc_ir`] statements (registers, the four flags Z N H C as separate
//!   values, memory accesses with their cycle offset inside the instruction) and a terminator
//!   (fall through, jump, call, return, `rst`, `halt`, `stop`, an indirect `jp hl`).
//!
//! Every form is checked against the runtime's interpreter on random states (difftests, all
//! Rust: the interpreter is the reference, and it in turn passes the CPU test ROMs).
