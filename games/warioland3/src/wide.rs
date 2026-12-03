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
pub fn objects(bus: &Bus, camera: (i32, i32)) -> Vec<(Sprite, bool)> {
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
            // The 8-bit place nearest the world position less the camera's.
            let near = |byte: u8, less: i32, approx: i32| {
                let d = (i32::from(byte) - less - approx).rem_euclid(256);
                approx + if d >= 128 { d - 256 } else { d }
            };
            let y = near(o[0x0d], 16, wy);
            let x = near(o[0x0e], 8, wx);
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
                out.push((
                    Sprite {
                        x: x + i32::from(dx as i8),
                        y: y + i32::from(dy as i8),
                        tile,
                        attr,
                    },
                    o[0] & 2 != 0,
                ));
                a += 4;
            }
        }
    }
    out
}

#[derive(Default)]
pub struct Levels {
    /// The multiples of 256 found last time (tried first).
    last: Option<(i32, i32)>,
    /// The part of the world the room shows (world pixels: left, top, right, bottom, exclusive).
    room: Option<(i32, i32, i32, i32)>,
    /// The objects' sprites as of the frame before (the picture shows what the game put into
    /// OAM then) and as of this one.
    shown: Vec<(Sprite, bool)>,
    next: Vec<(Sprite, bool)>,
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
    let block = usize::from(*sram.get(MAP + by * ROW + bx)?);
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

impl Surroundings for Levels {
    fn origin(&mut self, bus: &Bus) -> Option<(i32, i32)> {
        let o = self.find(bus);
        self.room = o.map(|_| room(bus));
        let now = o.map(|c| objects(bus, c)).unwrap_or_default();
        self.shown = std::mem::replace(&mut self.next, now);
        if o.is_none() {
            self.shown.clear();
        }
        o
    }

    fn sprites(&self, _bus: &Bus) -> Vec<Sprite> {
        self.shown.iter().map(|&(s, _)| s).collect()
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
    /// The sprites `sprites` gives that the game draws too (in OAM, where on the screen).
    pub fn drawn_by_the_game(&self) -> Vec<Sprite> {
        self.shown.iter().filter(|s| s.1).map(|&(s, _)| s).collect()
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
