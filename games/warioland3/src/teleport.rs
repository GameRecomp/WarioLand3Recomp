// SPDX-License-Identifier: MIT
//! The developer menu's way into a level (docs/DEVELOPMENT.md): the save as it is with the game in
//! progress dropped, the level and the time of day set (as the save editor does); the console is
//! started again with it and A pressed on the title and the map, unpaced, until the level's place
//! is found (`wide::Levels`). The window's run loop and the page's frame call both do it. To the
//! mini-golf the same way to the map, which is then switched to the golf's choice of courses
//! (docs/RESEARCH.md, "The game's modes"). To a boss into its level, and from the level's start
//! through the door of the fight's room: Wario's place set in the room and the level's door steps
//! run (fade out, the room loaded, Wario at its door, fade in), as the game goes through a door;
//! then Wario put where the fight is ([`settle`]). To the last fight from the map as the map's
//! own way there does: the stage 0xC8 and the level mode.

use rc_platform::{Arrival, Target, Teleport};
use rc_runtime::bus::Bus;

/// The game's mode (WRAM 0xC09B) and its step (0xC09C): the map's mode, and the mini-golf's
/// choice of courses (from the map, as the game has it from the map's golf).
const MODE: u16 = 0xc09b;
const STEP: u16 = 0xc09c;
const MODE_MAP: u8 = 0x01;
const MODE_LEVEL: u8 = 0x02;
const MODE_GOLF: u8 = 0x0a;
/// The stage (WRAM 0xCA06) of the last fight, as the map sets it.
const STAGE: u16 = 0xca06;
const STAGE_FINAL: u8 = 0xc8;
/// How far Wario is lifted out of a pipe a boss's door puts him in (pixels).
const LIFT: u16 = 48;
/// The level's steps: fading in at its start, playing, and the first of going through a door
/// (fade out, then the room loaded from Wario's place, fade in).
const STEP_FADE_IN: u8 = 2;
const STEP_PLAYING: u8 = 3;
const STEP_DOOR: u8 = 4;
/// The room the level shows (WRAM 0xC0A0): Wario's 256-pixel sector, row × 10 + column; 0 at the
/// level's start. Wario's world place: 0xCA61–0xCA64 (y, then x, high byte first).
const ROOM: u16 = 0xc0a0;
const WARIO: usize = 0x0a61;
/// The map's steps once it shows (its first steps load it).
const MAP_SHOWN: u8 = 8;

/// Frames the way into a level may take at most (it takes a few hundred).
pub const MOST_FRAMES: u64 = 6000;

/// The cartridge RAM to start again with for `t`, from the RAM as it is.
pub fn save_for(sram: &[u8], t: Teleport) -> Result<Vec<u8>, String> {
    let mut save = wl3save::Save::new(sram.to_vec())
        .map_err(|e| format!("the save cannot be read ({e}): play into the first level first"))?;
    save.drop_game();
    let level = match t.target() {
        Target::Golf | Target::Final => None,
        Target::Level(l) => Some((l, t.night)),
        Target::Room(l, ..) => Some((l, false)),
    };
    if let Some((level, night)) = level {
        save.set_level(usize::from(level))
            .and_then(|_| save.set_night(night))
            .map_err(|e| e.to_string())?;
    }
    Ok(save.bytes)
}

/// Frames the level shows (its place found) before it is sent through a room's door, while it
/// still fades in at its start: from there the door steps load the room as the game's own door
/// does; sent from the playing step, the room stays empty.
pub const SETTLE_FRAMES: u64 = 20;

/// Before each frame on the way: to the mini-golf, the map, once shown, switched to it; to a
/// boss, the level once playing from its start (`in_level` frames so far) sent through the fight
/// room's door.
pub fn steer(bus: &mut Bus, t: Teleport, in_level: u64) {
    let (mode, step) = (bus.peek(MODE), bus.peek(STEP));
    match t.target() {
        Target::Golf if mode == MODE_MAP && step >= MAP_SHOWN => {
            let (wram, _) = bus.wram_and_sram_mut();
            wram[usize::from(MODE - 0xc000)] = MODE_GOLF;
            wram[usize::from(STEP - 0xc000)] = 0;
        }
        Target::Final if mode == MODE_MAP && step >= MAP_SHOWN => {
            let (wram, _) = bus.wram_and_sram_mut();
            wram[usize::from(STAGE - 0xc000)] = STAGE_FINAL;
            wram[usize::from(MODE - 0xc000)] = MODE_LEVEL;
            wram[usize::from(STEP - 0xc000)] = 0;
        }
        Target::Room(_, room, _)
            if mode == MODE_LEVEL
                && step == STEP_FADE_IN
                && bus.peek(ROOM) == 0
                && in_level >= SETTLE_FRAMES =>
        {
            let (wram, _) = bus.wram_and_sram_mut();
            // In the room's sector, towards its middle: the door steps put Wario at the room's
            // door from there.
            wram[WARIO..WARIO + 4].copy_from_slice(&[room / 10, 0x90, room % 10, 0x50]);
            wram[usize::from(STEP - 0xc000)] = STEP_DOOR;
        }
        _ => {}
    }
}

/// Whether the target shows: the level (its place found), the mini-golf's courses, or the room,
/// playing.
pub fn there(bus: &Bus, t: Teleport, in_level: bool) -> bool {
    match t.target() {
        Target::Golf => bus.peek(MODE) == MODE_GOLF && bus.peek(STEP) >= 3,
        Target::Level(_) => in_level,
        // The fight's room, playing (the view may not find its place there: a boss's arena
        // is drawn apart from the level's map).
        Target::Room(_, room, _) => {
            bus.peek(MODE) == MODE_LEVEL && bus.peek(STEP) == STEP_PLAYING && bus.peek(ROOM) == room
        }
        Target::Final => {
            bus.peek(MODE) == MODE_LEVEL
                && bus.peek(STEP) == STEP_PLAYING
                && bus.peek(STAGE) == STAGE_FINAL
        }
    }
}

/// Once there: Wario put where a boss's fight is ([`Arrival`]).
pub fn settle(bus: &mut Bus, t: Teleport) {
    let Target::Room(_, _, at) = t.target() else {
        return;
    };
    let (wram, _) = bus.wram_and_sram_mut();
    let place = &mut wram[WARIO..WARIO + 4];
    let (y, x) = match at {
        Arrival::Door => return,
        Arrival::Lift => {
            let y = u16::from_be_bytes([place[0], place[1]]).saturating_sub(LIFT);
            (y, u16::from_be_bytes([place[2], place[3]]))
        }
        Arrival::At(y, x) => (y, x),
    };
    place[..2].copy_from_slice(&y.to_be_bytes());
    place[2..].copy_from_slice(&x.to_be_bytes());
}

/// The buttons for `k` frames in ([`buttons`]); none on the map on the way to the mini-golf
/// (A would go into a level), none in the level on the way to a room.
pub fn buttons_for(k: u64, bus: &Bus, t: Teleport) -> u8 {
    match t.target() {
        Target::Golf | Target::Final if bus.peek(MODE) == MODE_MAP => 0,
        Target::Room(..) if bus.peek(MODE) == MODE_LEVEL => 0,
        _ => buttons(k),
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
