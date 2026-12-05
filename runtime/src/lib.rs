// SPDX-License-Identifier: MIT
//! The machine the lifted code runs on (docs/ARCHITECTURE.md, "Runtime model").
//!
//! | Module | Job |
//! |--------|-----|
//! | [`bus`] | The memory map and its page tables, MBC5, I/O, OAM DMA, HDMA, joypad, serial; the hardware units |
//! | [`clock`] | Machine cycles and dots, double speed |
//! | [`interp`] | The SM83 interpreter: the reference, the whole game before M3, the fallback |
//! | [`lifted`] | Running lifted code: the dispatcher, the entry points generated code calls, the interpreter as fallback |
//! | [`machine`] | CPU, bus and host together: the event service, frames, saving, the run loop |
//! | [`rewind`] | The states of the last frames, to go back to (the setting `rewind`) |
//! | [`trace`] | Run traces for the discovery: code executed, entries, indirect jumps, odd returns |
//!
//! | [`native`] | The converter's native code: its helpers, the blob loaded into executable memory |

pub mod bundle;
pub mod bus;
pub mod clock;
pub mod interp;
pub mod lifted;
pub mod machine;
pub mod native;
pub mod rewind;
pub mod trace;

pub use machine::{input_script, Battery, Ctx, Machine, NoBattery, Surroundings};
pub use rc_abi::Cpu;
pub use rc_hw as hw;
