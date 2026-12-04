// SPDX-License-Identifier: MIT
//! The developer menu's way into a level (docs/DEVELOPMENT.md): the save as it is with the game in
//! progress dropped, the level and the time of day set (as the save editor does); the console is
//! started again with it and A pressed on the title and the map, unpaced, until the level's place
//! is found (`wide::Levels`). The window's run loop and the page's frame call both do it. To the
//! mini-golf the same way to the map, which is then switched to the golf's choice of courses
//! (docs/RESEARCH.md, "The game's modes").

use rc_platform::{Teleport, TELEPORT_GOLF};
use rc_runtime::bus::Bus;

/// The game's mode (WRAM 0xC09B) and its step (0xC09C): the map's mode, and the mini-golf's
/// choice of courses (from the map, as the game has it from the map's golf).
const MODE: u16 = 0xc09b;
const STEP: u16 = 0xc09c;
const MODE_MAP: u8 = 0x01;
const MODE_GOLF: u8 = 0x0a;
/// The map's steps once it shows (its first steps load it).
const MAP_SHOWN: u8 = 8;

/// Frames the way into a level may take at most (it takes a few hundred).
pub const MOST_FRAMES: u64 = 6000;

/// The cartridge RAM to start again with for `t`, from the RAM as it is.
pub fn save_for(sram: &[u8], t: Teleport) -> Result<Vec<u8>, String> {
    let mut save = wl3save::Save::new(sram.to_vec())
        .map_err(|e| format!("the save cannot be read ({e}): play into the first level first"))?;
    save.drop_game();
    if t.level != TELEPORT_GOLF {
        save.set_level(usize::from(t.level))
            .and_then(|_| save.set_night(t.night))
            .map_err(|e| e.to_string())?;
    }
    Ok(save.bytes)
}

/// Before each frame on the way: to the mini-golf, the map, once shown, switched to it.
pub fn steer(bus: &mut Bus, t: Teleport) {
    if t.level == TELEPORT_GOLF && bus.peek(MODE) == MODE_MAP && bus.peek(STEP) >= MAP_SHOWN {
        let (wram, _) = bus.wram_and_sram_mut();
        wram[usize::from(MODE - 0xc000)] = MODE_GOLF;
        wram[usize::from(STEP - 0xc000)] = 0;
    }
}

/// Whether the target shows: the level (its place found), or the mini-golf's courses.
pub fn there(bus: &Bus, t: Teleport, in_level: bool) -> bool {
    if t.level == TELEPORT_GOLF {
        bus.peek(MODE) == MODE_GOLF && bus.peek(STEP) >= 3
    } else {
        in_level
    }
}

/// The buttons for `k` frames in ([`buttons`]); none on the map on the way to the mini-golf
/// (A would go into a level).
pub fn buttons_for(k: u64, bus: &Bus, t: Teleport) -> u8 {
    if t.level == TELEPORT_GOLF && bus.peek(MODE) == MODE_MAP {
        0
    } else {
        buttons(k)
    }
}

/// The buttons held `k` frames after starting again: A for a few frames twice a second, from a
/// second on (the title, then the map).
pub fn buttons(k: u64) -> u8 {
    if k >= 60 && k % 30 < 4 {
        rc_platform::button::A
    } else {
        0
    }
}

/// Whether the way is over `k` frames in: in the level (its place found), or taking too long.
pub fn arrived(k: u64, in_level: bool) -> bool {
    (k > 60 && in_level) || k > MOST_FRAMES
}
