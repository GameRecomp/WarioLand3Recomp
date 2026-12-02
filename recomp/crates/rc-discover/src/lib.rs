// SPDX-License-Identifier: MIT
//! The code map of a banked cartridge.
//!
//! Planned (docs/PLAN.md, M2): functions and blocks keyed by (ROM bank, address); bank 0 code
//! (`0x0000..0x4000`) is the same in every bank context, code at `0x4000..0x8000` belongs to the
//! bank mapped while it runs. Recursive descent from the entry point (`0x0100`), the `rst` and
//! interrupt vectors and the manifest's seeds, tracking the MBC's ROM bank register as an
//! abstract value (constant writes to `0x2000..0x3000`, the game's own bank switch and far call
//! routines named as hints in `game.toml`); jump tables after `rst` and `jp hl`; addresses that
//! a run trace (`recomp trace`) saw executed. The result is a deterministic `codemap.json` and a
//! coverage report per bank.
