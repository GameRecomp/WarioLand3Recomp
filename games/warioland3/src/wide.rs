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

use rc_runtime::bus::Bus;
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

#[derive(Default)]
pub struct Levels {
    /// The multiples of 256 found last time (tried first).
    last: Option<(i32, i32)>,
    /// The part of the world the room shows (world pixels: left, top, right, bottom, exclusive).
    room: Option<(i32, i32, i32, i32)>,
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
        o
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
