// SPDX-License-Identifier: MIT
//! Wario Land 3's levels for the wider view (docs/PLAN.md M6c, docs/RESEARCH.md "Wider views"):
//! while a level runs, its whole map of 16 × 16 blocks is in cartridge RAM (one byte a block, 256
//! blocks a row, from SRAM 0x2000), and the four tiles and four CGB attributes of each block are
//! in WRAM (0xC600, and 0xD300 of bank 3). The screen's place in the level is SCX/SCY plus some
//! multiple of 256: the one whose blocks give the tiles the BG map shows.
//!
//! The room's bounds are the camera's (WRAM 0xC0B6–0xC0BA, set when a room is entered): beyond
//! them the map holds what the game never shows (below a floor the same row again and again), so
//! the view has bars there as at the level's edges.
//!
//! The objects (enemies, items) are drawn beyond the screen from the game's object table, as
//! the game would draw them: OAM's 8-bit positions cannot place them there, and the game draws
//! only those within 24 pixels of the screen (docs/RESEARCH.md, "Objects and the camera").

use rc_runtime::bus::Bus;
use rc_runtime::hw::wide::Sprite;
use rc_runtime::Surroundings;

const MAP: usize = 0x2000;
const ROW: usize = 256;
/// The map's rows: level area 1 (cartridge RAM 0x2000–0x4FFF). The rest of the RAM holds the
/// backup copy a save from the pause menu makes (area 2), which would fit the screen as well.
const ROWS: usize = 0x3000 / ROW;
const TILES: usize = 0x0600;
const ATTRS: usize = 3 * 0x1000 + 0x0300;

/// Screen cells compared to find the screen's place: a 5 × 5 grid over it.
const SAMPLES: [i32; 5] = [0, 5, 10, 14, 19];
const SAMPLE_ROWS: [i32; 5] = [0, 4, 8, 12, 17];

/// The object table: eight slots of 32 bytes from WRAM 0xD000 (bank 1).
const OBJECTS: usize = 0x1000;
const SLOT: usize = 32;

/// How far (pixels) an object's place on the screen may lie from its world position less the
/// camera's: a few pixels behind when it moves (at most 8 seen in every level), far off when the
/// slot holds another object's place.
const STALE: i32 = 16;

/// The sprites of the game's objects, as the game's own drawing gives them (bank 0, 0x3000): in
/// slot order, first those with flag bit 7 (in front), then the rest. A slot's byte 0 holds the
/// flags (bit 0 in use; bit 1 drawn, which the game clears beyond 24 pixels of the screen and
/// for hidden objects; bit 4 not drawn), bytes
/// 3–6 its world y and x, 0x0D and 0x0E its place on the screen as OAM would hold it (y + 16, x +
/// 8, 8 bits), 0x0F the frame, 0x10–0x11 its frame table and byte 7's high nibble the bank
/// (0x60 + that). A frame is a list of (y, x, tile, attributes), y and x signed from the
/// object's place, ended by 0x80. `camera` (the screen's world position) tells which of the
/// places OAM's 8 bits could mean. With each sprite whether the game draws it too (its object
/// has bit 1); the others lie beyond its window, though their frames may reach onto the screen.
/// Slots in `fresh` (a bit each) are left out unless the game draws them: taken this frame, they
/// may still hold the place and frame of the object before (a thrown one's first frame), which
/// the game puts right when its code first runs. So is an object beyond the window whose place
/// lies more than `STALE` pixels from its world position (the same, should the slot's new object
/// look like the old one).
pub fn objects(bus: &Bus, camera: (i32, i32), fresh: u8) -> Vec<ObjectSprite> {
    let w = bus.wram_banks();
    let rom = bus.rom();
    let mut out = Vec::new();
    for front in [true, false] {
        for slot in 0..8 {
            let o = &w[OBJECTS + slot * SLOT..][..SLOT];
            if o[0] & 0x11 != 0x01 || (o[0] & 0x80 != 0) != front {
                continue;
            }
            let word = |i: usize| i32::from(o[i]) | i32::from(o[i + 1]) << 8;
            // Within the game's window (bank 0x18, 0x707B) only what the game draws.
            let (wy, wx) = (word(3) - camera.1, word(5) - camera.0);
            if o[0] & 2 == 0 && (-24..176).contains(&wy) && (-24..184).contains(&wx) {
                continue;
            }
            if o[0] & 2 == 0 && fresh & 1 << slot != 0 {
                continue;
            }
            // The 8-bit place nearest the world position less the camera's.
            let near = |byte: u8, less: i32, approx: i32| {
                let d = (i32::from(byte) - less - approx).rem_euclid(256);
                approx + if d >= 128 { d - 256 } else { d }
            };
            let y = near(o[0x0d], 16, wy);
            let x = near(o[0x0e], 8, wx);
            // Beyond the window, a place far from the world position is another object's (the
            // slot taken over without a frame free between, the frame stale with it): drawn
            // objects lag their world position by a few pixels at most.
            if o[0] & 2 == 0 && ((y - wy).abs() > STALE || (x - wx).abs() > STALE) {
                continue;
            }
            let bank = 0x60 | usize::from(o[7] >> 4 & 7);
            let at = |a: usize| -> Option<u8> {
                (0x4000..0x8000)
                    .contains(&a)
                    .then(|| rom.get(bank * 0x4000 + a - 0x4000).copied())
                    .flatten()
            };
            let table = word(0x10) as usize + 2 * usize::from(o[0x0f]);
            let (Some(lo), Some(hi)) = (at(table), at(table + 1)) else {
                continue;
            };
            let mut a = usize::from(lo) | usize::from(hi) << 8;
            // At most OAM's 40.
            for _ in 0..40 {
                let Some(dy) = at(a).filter(|&b| b != 0x80) else {
                    break;
                };
                let (Some(dx), Some(tile), Some(attr)) = (at(a + 1), at(a + 2), at(a + 3)) else {
                    break;
                };
                out.push(ObjectSprite {
                    sprite: Sprite {
                        x: x + i32::from(dx as i8),
                        y: y + i32::from(dy as i8),
                        tile,
                        attr,
                    },
                    drawn: o[0] & 2 != 0,
                    // The slot, and what holds it (another object there is another group).
                    group: (slot as u32 + 1)
                        | u32::from(o[1]) << 4
                        | u32::from(o[2]) << 12
                        | u32::from(o[7]) << 20,
                    world: (word(5), word(3)),
                });
                a += 4;
            }
        }
    }
    out
}

/// An object's sprite: whether the game draws it too (in OAM), the object's group for the pictures
/// between frames (its slot and what holds it; Wario is group 0) and its place in the world.
#[derive(Clone, Copy, Debug)]
pub struct ObjectSprite {
    pub sprite: Sprite,
    pub drawn: bool,
    pub group: u32,
    pub world: (i32, i32),
}

/// Wario's place in the world (WRAM 0xCA61 y, 0xCA63 x, high byte first; docs/RESEARCH.md).
const WARIO_Y: usize = 0x0a61;
const WARIO_X: usize = 0x0a63;

/// Wario's place in the world.
fn wario(bus: &Bus) -> (i32, i32) {
    let w = bus.wram_banks();
    let word = |a: usize| i32::from(w[a]) << 8 | i32::from(w[a + 1]);
    (word(WARIO_X), word(WARIO_Y))
}

/// How far from Wario's place (on the screen: right, left, above, below) an OAM entry the
/// object table does not account for counts as his.
const WARIO_REACH: (i32, i32, i32, i32) = (40, 40, 56, 16);

/// Left, top, right, bottom.
type Rect = (i32, i32, i32, i32);

/// How far beyond the screen objects are made at most: inside the game's window where it keeps
/// them (111 pixels left, right and below, 92 above; bank 0x18, 0x7116), less half a block to
/// the sides and below. An object's sprites reach up to 16 pixels beyond its place (a stilt's cap
/// left of its pole, over a pole of background tiles): made only as its place comes into view,
/// the pole showed without its cap for a few frames at the view's edge.
const MAKE_SIDES: i32 = 103;
const MAKE_ABOVE: i32 = 76;
const MAKE_BELOW: i32 = 103;
/// Slots left free for the game's own (it makes the objects of the column it streams in).
const KEEP_FREE: usize = 2;

/// Makes the objects of the level's map within `beyond` pixels of the screen (each side; at most
/// the `MAKE_` reaches) as the game makes them when its BG ring reaches their column (bank 3,
/// 0x5132, and bank 0x19, 0x40E5), so a wider view shows them alive. A block of the map with bit
/// 7 holds an object not made yet, its kind (1–15) a nibble at 0xB0 + x / 2 of the map's row
/// (high nibble for even x); the room's kinds are a table of pointers at bank 1's 0xD120 into
/// bank 0x19. Making one clears bit 7 and fills a free slot; the slot points back at the block
/// (bytes 1–2), where the game sets bit 7 again when it removes the object. Only inside the
/// room's bounds (widened by the 24 pixels the game streams ahead), and not while the game
/// makes none (0xCED4). As the game looks at a column once, as it comes into reach, only blocks
/// that were not in reach the frame before (`last`, blocks: left, top, right, bottom inclusive)
/// are looked at: an object removed (defeated, or left behind) comes back only once its place
/// has been out of reach. Returns the blocks in reach now.
fn make_objects(
    bus: &mut Bus,
    room: Rect,
    beyond: (usize, usize),
    last: Option<Rect>,
    made: &mut u64,
) -> Option<Rect> {
    let kinds: Vec<Option<[u8; 8]>> = {
        let w = bus.wram_banks();
        let rom = bus.rom();
        (0..15)
            .map(|k| {
                let at = 0x1000 + 0x120 + 2 * k;
                let p = usize::from(w[at]) | usize::from(w[at + 1]) << 8;
                if !(0x4000..0x7ff8).contains(&p) {
                    return None;
                }
                let o = 0x19 * 0x4000 + p - 0x4000;
                rom.get(o..o + 8).map(|b| b.try_into().unwrap())
            })
            .collect()
    };
    let (wram, sram) = bus.wram_and_sram_mut();
    if wram[0x0ed4] != 0 || sram.len() < 0x8000 {
        return None;
    }
    let word = |hi: usize| i32::from(wram[hi]) << 8 | i32::from(wram[hi + 1]);
    let (cy, cx) = (word(0xac4), word(0xac6));
    let (bx, by) = (beyond.0 as i32, beyond.1 as i32);
    let x0 = (cx - (bx + 16).min(MAKE_SIDES)).max(room.0 - 24);
    let x1 = (cx + 160 + (bx + 16).min(MAKE_SIDES)).min(room.2 + 24);
    let y0 = (cy - (by + 16).min(MAKE_ABOVE)).max(room.1 - 24);
    let y1 = (cy + 144 + (by + 16).min(MAKE_BELOW)).min(room.3 + 24);
    // Objects stand at a block's bottom middle: x = 16 bx + 8, y = 16 by + 16.
    let (bx0, bx1) = (
        (x0 - 8).div_euclid(16).max(0),
        (x1 - 8).div_euclid(16).min(0x9f),
    );
    let (by0, by1) = (
        (y0 - 16).div_euclid(16).max(0),
        (y1 - 16).div_euclid(16).min(ROWS as i32 - 1),
    );
    let was = |x: i32, y: i32| {
        last.is_some_and(|(l, t, r, b)| (l..=r).contains(&x) && (t..=b).contains(&y))
    };
    for bxi in bx0..=bx1 {
        for byi in by0..=by1 {
            if was(bxi, byi) {
                continue;
            }
            let (bxu, byu) = (bxi as usize, byi as usize);
            let block = MAP + byu * ROW + bxu;
            if sram[block] & 0x80 == 0 {
                continue;
            }
            let nibbles = sram[MAP + byu * ROW + 0xb0 + bxu / 2];
            let kind = if bxu % 2 == 0 {
                nibbles >> 4
            } else {
                nibbles & 0x0f
            };
            let Some(Some(p)) = kinds.get(usize::from(kind).wrapping_sub(1)) else {
                continue;
            };
            let free: Vec<usize> = (0..8)
                .filter(|&k| wram[OBJECTS + k * SLOT] & 1 == 0)
                .collect();
            if free.len() <= KEEP_FREE {
                // As the game, which leaves an object out when no slot is free.
                continue;
            }
            sram[block] &= 0x7f;
            let o = &mut wram[OBJECTS + free[0] * SLOT..][..SLOT];
            let (y, x) = (byi * 16 + 16, bxi * 16 + 8);
            o[1] = bxu as u8;
            o[2] = 0xa0 + byu as u8;
            o[3..5].copy_from_slice(&(y as u16).to_le_bytes());
            o[5..7].copy_from_slice(&(x as u16).to_le_bytes());
            o[7..10].copy_from_slice(&p[0..3]);
            o[0x0a] = 0;
            o[0x0f] = 0;
            o[0x10..0x12].copy_from_slice(&p[3..5]);
            o[0x14] = 0x7f;
            o[0x1a] = 0x21;
            o[0x1b] = 0;
            o[0x1c] = 0x82;
            o[0x1e..0x20].copy_from_slice(&p[5..7]);
            o[0] = p[7] | 0x11;
            *made += 1;
        }
    }
    Some((bx0, by0, bx1, by1))
}

#[derive(Default)]
pub struct Levels {
    /// The multiples of 256 found last time (tried first).
    last: Option<(i32, i32)>,
    /// The part of the world the room shows (world pixels: left, top, right, bottom, exclusive).
    room: Option<(i32, i32, i32, i32)>,
    /// The objects' sprites as of the frame before (the picture shows what the game put into
    /// OAM then) and as of this one.
    shown: Vec<ObjectSprite>,
    next: Vec<ObjectSprite>,
    /// Wario's place in the world and on the screen, likewise.
    wario_shown: Option<((i32, i32), (i32, i32))>,
    wario_next: Option<((i32, i32), (i32, i32))>,
    /// The blocks within reach of `make_objects` the frame before, and in which room.
    reach: Option<(Rect, Rect)>,
    made: u64,
    /// Each slot's object as of the frame before.
    slots: Slots,
    /// The rumble's effects (crate::rumble).
    rumbler: crate::rumble::Rumbler,
}

/// Each slot's object: its back-pointer and byte 7 (none: the slot is free).
type Slots = [Option<(u8, u8, u8)>; 8];

/// The slots taken since `before` (a bit each), and what each holds now.
fn fresh_slots(bus: &Bus, before: &Slots) -> (u8, Slots) {
    let w = bus.wram_banks();
    let mut now = [None; 8];
    let mut fresh = 0;
    for (slot, n) in now.iter_mut().enumerate() {
        let o = &w[OBJECTS + slot * SLOT..][..SLOT];
        *n = (o[0] & 1 != 0).then_some((o[1], o[2], o[7]));
        if n.is_some() && *n != before[slot] {
            fresh |= 1 << slot;
        }
    }
    (fresh, now)
}

/// The world the camera can show in this room: its bounds for the screen's top left (Wario
/// Land 3's camera clamps to them) widened by a screen.
fn room(bus: &Bus) -> (i32, i32, i32, i32) {
    let w = bus.wram_banks();
    let (bottom, top, left, right, flags) = (
        i32::from(w[0xb6]),
        i32::from(w[0xb7]),
        i32::from(w[0xb8]),
        i32::from(w[0xb9]),
        w[0xba],
    );
    let bit = |b: u8| flags & (1 << b) != 0;
    let x0 = left * 256 + if bit(5) { 0x20 } else { 0 };
    let x1 = (right - 1) * 256 + if bit(4) { 0x40 } else { 0x60 };
    let y0 = top * 256 + if bit(6) { 0x20 } else { 0 };
    let y1 = (bottom - 1) * 256 + if bit(7) { 0x48 } else { 0x68 };
    (x0, y0, x1 + 160, y1 + 144)
}

fn cell(bus: &Bus, cx: i32, cy: i32) -> Option<(u8, u8)> {
    if cx < 0 || cy < 0 {
        return None;
    }
    let (bx, by) = (cx as usize / 2, cy as usize / 2);
    if bx >= ROW || by >= ROWS {
        return None;
    }
    let sram = bus.sram();
    let wram = bus.wram_banks();
    // Bit 7 marks a block whose object is not made yet (`make_objects`): not part of the block.
    let block = usize::from(*sram.get(MAP + by * ROW + bx)? & 0x7f);
    let k = (cy as usize & 1) * 2 + (cx as usize & 1);
    Some((wram[TILES + block * 4 + k], wram[ATTRS + block * 4 + k]))
}

/// How many sample cells of the screen the level map explains with the screen's top left at
/// world pixel (`wx`, `wy`).
fn matches(bus: &Bus, wx: i32, wy: i32, rows: &[i32]) -> usize {
    let p = &bus.ppu;
    let vram = bus.vram_banks();
    let map = if p.lcdc & 8 != 0 { 0x1c00 } else { 0x1800 };
    let mut n = 0;
    for &j in rows {
        for &i in &SAMPLES {
            let (px, py) = (wx + i * 8, wy + j * 8);
            let (cx, cy) = (px.div_euclid(8), py.div_euclid(8));
            let ring = (cy.rem_euclid(32) * 32 + cx.rem_euclid(32)) as usize;
            if cell(bus, cx, cy) == Some((vram[map + ring], vram[0x2000 + map + ring])) {
                n += 1;
            }
        }
    }
    n
}

/// The game's scene state (WRAM 0xC09C, docs/RESEARCH.md): 19 while the story after "New Game"
/// plays (the forest, the cave, the music box, the temple's talk).
const SCENE_STATE: u16 = 0xc09c;

/// The game's language (0 Japanese, 1 English), as the title screen sets it and the save keeps
/// it (docs/SAVES.md).
const LANGUAGE: u16 = 0xca46;
const STORY: u8 = 19;

/// The frame textures of screens without a map (their tiles' shapes, `TileKey::shape_hash`): the
/// orange checks around the map and the level names, the green ones around the attract demo's
/// lesson, the red and green ones around the pause menu (one tile in two palettes). The tiles at
/// the picture's edge carry its border line, so the texture comes from these.
const FRAME_TEXTURES: [u64; 4] = [
    0x4c8c_2d06_23b7_90d5,
    0xd519_a355_a976_1bad,
    0x8463_251c_d857_f4dd,
    0x83f0_d668_e6d7_fcd3,
];

/// Frame textures only in runs along a row: the two blues of the time attack's best times (one
/// tile in two palettes, in the map's rows below the list), a check the map's picture uses too
/// (its mountain), where it is no frame.
const ROW_TEXTURES: [u64; 1] = [0xae5c_0427_abc3_1345];

impl Surroundings for Levels {
    fn calls_to_watch(&self) -> Option<rc_runtime::bus::CallWatch> {
        Some(crate::rumble::calls_to_watch())
    }

    fn rumble(
        &mut self,
        bus: &Bus,
        calls: &[rc_runtime::bus::WatchedCall],
    ) -> Option<rc_platform::Rumble> {
        // Wario's state only where a level's place is found.
        let wario = self.find(bus).map(|_| crate::rumble::wario(bus));
        self.rumbler.frame(calls, wario)
    }

    fn edit(&mut self, bus: &mut Bus, edit: rc_platform::DevEdit) {
        match crate::progress::edit(bus, edit) {
            Ok(()) => eprintln!("developer: {edit:?}"),
            Err(e) => eprintln!("developer: {edit:?}: {e}"),
        }
    }

    fn language(&mut self, bus: &mut Bus, english: bool) {
        let (wram, _) = bus.wram_and_sram_mut();
        wram[usize::from(LANGUAGE - 0xc000)] = u8::from(english);
    }

    fn original_only(&self, bus: &Bus) -> bool {
        bus.peek(SCENE_STATE) == STORY
    }

    fn frame_texture(&self, shape: u64) -> bool {
        FRAME_TEXTURES.contains(&shape)
    }

    fn row_texture(&self, shape: u64) -> bool {
        ROW_TEXTURES.contains(&shape)
    }

    fn origin(&mut self, bus: &Bus) -> Option<(i32, i32)> {
        let o = self.find(bus);
        self.room = o.map(|_| room(bus));
        let (fresh, slots) = fresh_slots(bus, &self.slots);
        self.slots = slots;
        let now = o.map(|c| objects(bus, c, fresh)).unwrap_or_default();
        self.shown = std::mem::replace(&mut self.next, now);
        let w = o.map(|c| {
            let at = wario(bus);
            (at, (at.0 - c.0, at.1 - c.1))
        });
        self.wario_shown = std::mem::replace(&mut self.wario_next, w);
        if o.is_none() {
            self.shown.clear();
            self.wario_shown = None;
        }
        o
    }

    fn objects_for_view(&mut self, bus: &mut Bus, beyond: (usize, usize)) {
        // Only where the screen's place was found in the frame before (a level, its room).
        let Some(room) = self.room else {
            self.reach = None;
            return;
        };
        let last = self.reach.filter(|(r, _)| *r == room).map(|(_, b)| b);
        self.reach = make_objects(bus, room, beyond, last, &mut self.made).map(|b| (room, b));
    }

    fn sprites(&self, _bus: &Bus) -> Vec<Sprite> {
        self.shown.iter().map(|s| s.sprite).collect()
    }

    fn anchors(&self, oam: &[u8; 160]) -> rc_runtime::hw::objects::Anchors {
        let mut out = [None; 40];
        for (i, a) in out.iter_mut().enumerate() {
            let e = &oam[i * 4..i * 4 + 4];
            let (x, y) = (i32::from(e[1]) - 8, i32::from(e[0]) - 16);
            if !(-8..160).contains(&x) || !(-16..144).contains(&y) {
                continue;
            }
            // An object of the table drawn by the game (that entry exactly).
            if let Some(s) = self.shown.iter().find(|s| {
                s.drawn
                    && (s.sprite.x, s.sprite.y, s.sprite.tile, s.sprite.attr) == (x, y, e[2], e[3])
            }) {
                *a = Some((s.group, s.world.0, s.world.1));
                continue;
            }
            // Else Wario's: around his place, in his palette (0) and bank (0).
            if let Some((world, screen)) = self.wario_shown {
                let (r, l, up, down) = WARIO_REACH;
                let (dx, dy) = (x - screen.0, y - screen.1);
                if e[3] & 0x0f == 0 && (-l..=r).contains(&dx) && (-up..=down).contains(&dy) {
                    *a = Some((0, world.0, world.1));
                }
            }
        }
        out
    }

    fn sides(&self) -> Option<(i32, i32)> {
        self.room.map(|(left, _, right, _)| (left, right))
    }

    fn cell(&self, bus: &Bus, cx: i32, cy: i32) -> Option<(u8, u8)> {
        if let Some((x0, y0, x1, y1)) = self.room {
            // A cell partly inside is drawn whole (bounds need not be cell-aligned).
            if cx * 8 + 8 <= x0 || cx * 8 >= x1 || cy * 8 + 8 <= y0 || cy * 8 >= y1 {
                return None;
            }
        }
        cell(bus, cx, cy)
    }
}

impl Levels {
    /// How many objects were made for the view so far (`objects_for_view`).
    pub fn made(&self) -> u64 {
        self.made
    }

    /// The sprites `sprites` gives that the game draws too (in OAM, where on the screen).
    pub fn drawn_by_the_game(&self) -> Vec<Sprite> {
        self.shown
            .iter()
            .filter(|s| s.drawn)
            .map(|s| s.sprite)
            .collect()
    }

    fn find(&mut self, bus: &Bus) -> Option<(i32, i32)> {
        let p = &bus.ppu;
        if p.lcdc & 1 == 0 || bus.sram().len() < 0x8000 {
            return None;
        }
        // Rows the window does not cover.
        let window_top = if p.lcdc & 0x20 != 0 {
            i32::from(p.wy)
        } else {
            144
        };
        let rows: Vec<i32> = SAMPLE_ROWS
            .iter()
            .copied()
            .filter(|&j| j * 8 + 8 <= window_top)
            .collect();
        if rows.len() < 3 {
            return None;
        }
        let (scx, scy) = (i32::from(p.scx), i32::from(p.scy));
        // All but two (a block broken in one map a frame before the other).
        let need = rows.len() * SAMPLES.len() - 2;
        let at = |k: (i32, i32)| (scx + 256 * k.0, scy + 256 * k.1);
        // Where it was, or next to it (the scroll crossed a multiple of 256).
        if let Some((kx, ky)) = self.last {
            for k in [
                (kx, ky),
                (kx + 1, ky),
                (kx - 1, ky),
                (kx, ky + 1),
                (kx, ky - 1),
            ] {
                let (wx, wy) = at(k);
                if k.0 >= 0 && k.1 >= 0 && matches(bus, wx, wy, &rows) >= need {
                    self.last = Some(k);
                    return Some((wx, wy));
                }
            }
        }
        let mut found = None;
        for ky in 0..(ROWS * 16 / 256) as i32 {
            for kx in 0..(ROW * 16 / 256) as i32 {
                let (wx, wy) = at((kx, ky));
                if matches(bus, wx, wy, &rows) >= need {
                    if found.is_some() {
                        // Two places fit (a screen of one kind of block): not sure where.
                        return None;
                    }
                    found = Some((kx, ky));
                }
            }
        }
        self.last = found.or(self.last);
        found.map(at)
    }
}
