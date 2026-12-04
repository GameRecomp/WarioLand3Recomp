// SPDX-License-Identifier: MIT
//! The developer menu's way into a level (docs/DEVELOPMENT.md): the save as it is with the game in
//! progress dropped, the level and the time of day set (as the save editor does); the console is
//! started again with it and A pressed on the title and the map, unpaced, until the level's place
//! is found (`wide::Levels`). The window's run loop and the page's frame call both do it.

use rc_platform::Teleport;

/// Frames the way into a level may take at most (it takes a few hundred).
pub const MOST_FRAMES: u64 = 6000;

/// The cartridge RAM to start again with for `t`, from the RAM as it is.
pub fn save_for(sram: &[u8], t: Teleport) -> Result<Vec<u8>, String> {
    let mut save = wl3save::Save::new(sram.to_vec())
        .map_err(|e| format!("the save cannot be read ({e}): play into the first level first"))?;
    save.drop_game();
    save.set_level(usize::from(t.level))
        .and_then(|_| save.set_night(t.night))
        .map_err(|e| e.to_string())?;
    Ok(save.bytes)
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
