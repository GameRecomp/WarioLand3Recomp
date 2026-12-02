// SPDX-License-Identifier: MIT
//! The machine the lifted code runs on (docs/ARCHITECTURE.md, "Runtime model").
//!
//! Planned modules (docs/PLAN.md, M1 and M3):
//!
//! | Module | Job |
//! |--------|-----|
//! | `bus` | The memory map: the page tables of [`rc_abi::Cpu`], the slow paths (OAM, I/O, HRAM, MBC writes), VRAM and WRAM banking |
//! | `mbc5` | ROM bank (9 bits), RAM bank and enable; the battery RAM saved to the user directory |
//! | `sched` | The cycle counter in dots, the double speed switch, the next event's deadline |
//! | `irq` | IE, IF, IME and the `ei` delay; entering a handler from `service`; `halt` skipping to the next event |
//! | `interp` | The SM83 interpreter: the reference for the difftests, the whole game before M3, and the fallback for code in RAM or not found statically |
//! | `dispatch` | (bank, address) to a lifted entry, per bank sorted tables and a small direct-mapped cache; misses to the interpreter, recorded for discovery |
//! | `trace` | Run traces: every block entry and indirect target the interpreter executes (`recomp trace`, `RC_TRACE`) |
//! | `native` | The converter's code blobs mapped executable (and found in place on iOS) |
//! | `host` | Files, clock, settings (`RC_*`), logging: `std` natively, the player's imports in the browser |

pub use rc_abi::Cpu;
pub use rc_hw as hw;
