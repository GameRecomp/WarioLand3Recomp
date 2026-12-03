// SPDX-License-Identifier: MIT
//! The picture made again from the background and the objects, each object moved by its own
//! offset (docs/PLAN.md M6c, objects interpolated): what the window draws between two frames on a
//! display faster than the Game Boy.
//!
//! The PPU records, when asked, each pixel's background colour before objects and whether it
//! would cover an object ([`Under`]); [`Objects`] keeps that with what the objects need (OAM,
//! VRAM, the palettes, LCDC and OPRI as the frame ends) and composes them as the PPU does: up to
//! ten objects a line, the lower OAM index in front (or the smaller x with OPRI set), colour 0
//! clear, behind the background where it says so. With every offset zero the result is the
//! picture (a test over a whole run holds it).

use crate::ppu::{Ppu, Vram};
use crate::{SCREEN_H, SCREEN_W};

/// The background under the objects, per pixel: its colour, and bit 0 its colour index is not 0,
/// bit 1 its tile has priority.
#[derive(Clone)]
pub struct Under {
    pub rgb: Box<[u32; SCREEN_W * SCREEN_H]>,
    pub cover: Box<[u8; SCREEN_W * SCREEN_H]>,
}

impl Default for Under {
    fn default() -> Under {
        Under {
            rgb: Box::new([0; SCREEN_W * SCREEN_H]),
            cover: Box::new([0; SCREEN_W * SCREEN_H]),
        }
    }
}

/// A frame's objects and the background under them.
#[derive(Clone)]
pub struct Objects {
    pub under: Under,
    pub oam: [u8; 160],
    vram: Box<Vram>,
    obj_rgb: [u32; 32],
    lcdc: u8,
    opri: u8,
}

impl std::fmt::Debug for Objects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Objects").field("lcdc", &self.lcdc).finish()
    }
}

impl Objects {
    /// The objects as they are at the end of the frame the PPU just drew, when it recorded the
    /// background under them.
    pub fn capture(ppu: &Ppu, vram: &Vram) -> Option<Objects> {
        let under = ppu.under.as_deref()?.clone();
        Some(Objects {
            under,
            oam: ppu.oam,
            vram: Box::new(*vram),
            obj_rgb: *ppu.colors_now().1,
            lcdc: ppu.lcdc,
            opri: ppu.opri,
        })
    }

    /// Object `i`'s place on the screen (its top left) and its tile and attributes.
    pub fn slot(&self, i: usize) -> ((i32, i32), (u8, u8)) {
        let o = &self.oam[i * 4..i * 4 + 4];
        ((i32::from(o[1]) - 8, i32::from(o[0]) - 16), (o[2], o[3]))
    }

    /// The picture with object `i` moved by `offsets[i]` pixels.
    pub fn compose(&self, offsets: &[(i32, i32); 40], out: &mut [u32]) {
        out[..SCREEN_W * SCREEN_H].copy_from_slice(&self.under.rgb[..]);
        if self.lcdc & 2 == 0 {
            return;
        }
        let tall = self.lcdc & 4 != 0;
        let height = if tall { 16 } else { 8 };
        for ly in 0..SCREEN_H as i32 {
            // This line's objects: the first ten in OAM order whose rows cover it.
            let mut picked = [0usize; 10];
            let mut n = 0;
            for i in 0..40 {
                let y = i32::from(self.oam[i * 4]) - 16 + offsets[i].1;
                if ly >= y && ly < y + height {
                    picked[n] = i;
                    n += 1;
                    if n == 10 {
                        break;
                    }
                }
            }
            let picked = &mut picked[..n];
            if self.opri & 1 != 0 {
                picked.sort_by_key(|&i| (self.oam[i * 4 + 1], i));
            }
            let mut taken = [false; SCREEN_W];
            for &i in picked.iter() {
                let o = &self.oam[i * 4..i * 4 + 4];
                let y = i32::from(o[0]) - 16 + offsets[i].1;
                let x = i32::from(o[1]) - 8 + offsets[i].0;
                let (mut tile, attr) = (o[2], o[3]);
                let mut row = ly - y;
                if attr & 0x40 != 0 {
                    row = height - 1 - row;
                }
                if tall {
                    tile &= 0xfe;
                }
                let bank = if attr & 8 != 0 { 0x2000 } else { 0 };
                let addr = bank + usize::from(tile) * 16 + row as usize * 2;
                let (lo, hi) = (self.vram[addr], self.vram[addr + 1]);
                for px in 0..8 {
                    let sx = x + px;
                    if !(0..SCREEN_W as i32).contains(&sx) {
                        continue;
                    }
                    let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                    let color = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
                    let sx = sx as usize;
                    if color == 0 || taken[sx] {
                        continue;
                    }
                    taken[sx] = true;
                    let at = ly as usize * SCREEN_W + sx;
                    let cover = self.under.cover[at];
                    let bg_wins = self.lcdc & 1 != 0
                        && cover & 1 != 0
                        && (cover & 2 != 0 || attr & 0x80 != 0);
                    if !bg_wins {
                        out[at] = self.obj_rgb[usize::from(attr & 7) * 4 + usize::from(color)];
                    }
                }
            }
        }
    }
}

/// Each object's step from the frame before to this one, where it is one to draw smoothly: the
/// same tile and attributes, on the screen in both, moved and by at most `margin` each way.
pub fn object_steps(last: &[u8; 160], now: &[u8; 160], margin: i32) -> [(i32, i32); 40] {
    let mut out = [(0, 0); 40];
    for (i, o) in out.iter_mut().enumerate() {
        let (a, b) = (&last[i * 4..i * 4 + 4], &now[i * 4..i * 4 + 4]);
        let shown = |o: &[u8]| (1..160).contains(&o[0]) && (1..168).contains(&o[1]);
        if a[2..] != b[2..] || !shown(a) || !shown(b) {
            continue;
        }
        let d = (
            i32::from(b[1]) - i32::from(a[1]),
            i32::from(b[0]) - i32::from(a[0]),
        );
        if d.0.abs() <= margin && d.1.abs() <= margin {
            *o = d;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_only_for_the_same_object_nearby() {
        let mut a = [0u8; 160];
        let mut b = [0u8; 160];
        // Slot 0 moves by (2, -1); slot 1 changes its tile; slot 2 jumps; slot 3 is parked.
        a[0..4].copy_from_slice(&[50, 60, 4, 0]);
        b[0..4].copy_from_slice(&[49, 62, 4, 0]);
        a[4..8].copy_from_slice(&[50, 60, 4, 0]);
        b[4..8].copy_from_slice(&[50, 61, 6, 0]);
        a[8..12].copy_from_slice(&[50, 60, 4, 0]);
        b[8..12].copy_from_slice(&[50, 100, 4, 0]);
        b[12..16].copy_from_slice(&[0, 10, 4, 0]);
        let s = object_steps(&a, &b, 8);
        assert_eq!(s[0], (2, -1));
        assert_eq!(s[1], (0, 0));
        assert_eq!(s[2], (0, 0));
        assert_eq!(s[3], (0, 0));
    }

    #[test]
    fn an_object_moved_and_behind_the_background() {
        let mut ppu = Ppu::default();
        ppu.lcdc = 0x83; // objects on, 8 × 8, BG priority on
        let mut vram = [0u8; 0x4000];
        vram[16..32].fill(0xff); // tile 1: colour 3
        ppu.oam[0..4].copy_from_slice(&[16 + 10, 8 + 20, 1, 0]);
        let mut under = Under::default();
        // The BG covers objects at (25, 10) (colour index not 0, priority).
        under.cover[10 * SCREEN_W + 25] = 3;
        ppu.under = Some(Box::new(under));
        let o = Objects::capture(&ppu, &vram).unwrap();
        let mut out = vec![0u32; SCREEN_W * SCREEN_H];
        let mut off = [(0, 0); 40];
        o.compose(&off, &mut out);
        let ink = ppu.colors_now().1[3];
        assert_eq!(out[10 * SCREEN_W + 20], ink);
        assert_eq!(out[10 * SCREEN_W + 25], 0, "behind the background");
        off[0] = (-3, 2);
        o.compose(&off, &mut out);
        assert_eq!(out[12 * SCREEN_W + 17], ink);
        assert_eq!(out[10 * SCREEN_W + 20], 0, "moved away");
    }
}
