// SPDX-License-Identifier: MIT
//! The machine the lifted code runs on (docs/ARCHITECTURE.md, "Runtime model").
//!
//! | Module | Job |
//! |--------|-----|
//! | [`bus`] | The memory map and its page tables, MBC5, I/O, OAM DMA, HDMA, joypad, serial; the hardware units |
//! | [`clock`] | Machine cycles and dots, double speed |
//! | [`interp`] | The SM83 interpreter: the reference, the whole game before M3, the fallback |
//! | [`machine`] | CPU, bus and host together: the event service, frames, saving, the run loop |
//! | [`trace`] | Run traces for the discovery: code executed, entries, indirect jumps, odd returns |
//!
//! Planned: `dispatch` (lifted entries by bank and address, M3), `native` (the converter's code blobs, M7).

pub mod bus;
pub mod clock;
pub mod interp;
pub mod machine;
pub mod trace;

pub use machine::{Battery, Machine, NoBattery};
pub use rc_abi::Cpu;
pub use rc_hw as hw;
