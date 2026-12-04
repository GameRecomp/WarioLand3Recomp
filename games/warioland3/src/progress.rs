// SPDX-License-Identifier: MIT
//! The developer menu's changes to the game's progress (docs/DEVELOPMENT.md): made in the
//! battery RAM as the save editor makes them (`wl3save`, its sums made again) and in WRAM, where
//! the running game keeps its progress and from where it writes the next save. So they show at
//! once where the game reads them (the coins on the map and in the golf) and stay.

use rc_platform::DevEdit;
use rc_runtime::bus::Bus;
use wl3save::{Mem, Save, LEVELS, TREASURES};

/// Makes `e`; an error when the battery RAM holds no progress yet (a new cartridge).
pub fn edit(bus: &mut Bus, e: DevEdit) -> Result<(), String> {
    let mut save = Save::new(bus.sram().to_vec())
        .map_err(|e| format!("the save cannot be read ({e}): play into the first level first"))?;
    let err = |e: wl3save::Error| e.to_string();
    let changed: Vec<Mem> = match e {
        DevEdit::Coins(n) => {
            save.set_coins(n.min(999)).map_err(err)?;
            vec![Mem::Ca(0x04), Mem::Ca(0x05)]
        }
        DevEdit::Complete => {
            for t in 1..=TREASURES {
                save.set_treasure(t, true).map_err(err)?;
            }
            for l in 1..=LEVELS {
                save.set_music_coins(l, true).map_err(err)?;
            }
            save.set_cleared(true).map_err(err)?;
            // Bit 0: the game's own mark of all treasures found.
            let open = save.get(Mem::Ca(0x3d)).unwrap_or(0) | 1;
            save.set(Mem::Ca(0x3d), open).map_err(err)?;
            (0..=0x0c)
                .map(Mem::Bank2)
                .chain((0x39..=0x3a).map(Mem::Ca))
                .chain((0x3d..=0x41).map(Mem::Ca))
                .collect()
        }
    };
    let (wram, sram) = bus.wram_and_sram_mut();
    for m in changed {
        if let Some(v) = save.get(m) {
            let at = match m {
                Mem::Ca(o) => 0x0a00 + usize::from(o),
                Mem::Bank2(o) => 0x2000 + usize::from(o),
                Mem::Bank1(o) => 0x1000 + usize::from(o),
            };
            wram[at] = v;
        }
    }
    sram.copy_from_slice(&save.bytes[..sram.len()]);
    Ok(())
}
