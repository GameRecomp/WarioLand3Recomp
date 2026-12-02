// SPDX-License-Identifier: MIT
//! Lifted code as native machine code with Cranelift, for the converter: no Rust compiler on the
//! player's machine (docs/PLAN.md, M7). Targets as in TechnoMageRecomp: `x86_64-sysv`,
//! `x86_64-windows`, `arm64-linux`, `arm64-apple`, `arm64-windows`; one position-independent code
//! blob per target that the shell maps (or, on iOS, finds in its own `__TEXT,__rcode`).
