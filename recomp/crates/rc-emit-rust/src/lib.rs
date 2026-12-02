// SPDX-License-Identifier: MIT
//! Lifted code as Rust, for development builds (docs/PLAN.md, M3).
//!
//! One Rust function per guest function (`b05_4a3c(c: &mut Cpu) -> Flow`), its blocks as
//! `loop { match }`, grouped one module per ROM bank, built in shard crates that depend only on
//! `rc-abi`; a sorted dispatch table per bank. Deterministic output.
