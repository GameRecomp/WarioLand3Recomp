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

/// Each OAM entry's group, where the game module knows it (an object of the game made of several
/// entries, as Wario): the group's name and its place in the world, which moves the whole group
/// between two frames as one, whatever entries its next animation frame takes.
pub type Anchors = [Option<(u32, i32, i32)>; 40];

/// A frame's objects and the background under them.
#[derive(Clone)]
pub struct Objects {
    pub under: Under,
    pub oam: [u8; 160],
    /// The entries' groups (none known: each entry by itself).
    pub anchors: Anchors,
    vram: Box<Vram>,
    obj_rgb: [u32; 32],
    lcdc: u8,
    opri: u8,
    /// Every object on a line, not the first ten (the PPU's `all_objects`).
    all: bool,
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
            anchors: [None; 40],
            vram: Box::new(*vram),
            obj_rgb: *ppu.colors_now().1,
            lcdc: ppu.lcdc,
            opri: ppu.opri,
            all: ppu.all_objects,
        })
    }

    /// Object `i`'s place on the screen (its top left) and its tile and attributes.
    pub fn slot(&self, i: usize) -> ((i32, i32), (u8, u8)) {
        let o = &self.oam[i * 4..i * 4 + 4];
        ((i32::from(o[1]) - 8, i32::from(o[0]) - 16), (o[2], o[3]))
    }

    /// The picture with object `i` moved by `offsets[i]` pixels.
    pub fn compose(&self, offsets: &[(i32, i32); 40], out: &mut [u32]) {
        let mut f = [(0.0, 0.0); 40];
        for (f, &(x, y)) in f.iter_mut().zip(offsets) {
            *f = (x as f32, y as f32);
        }
        self.compose_scaled(&f, 1, out);
    }

    /// As [`Objects::compose`] at `scale` times the screen's pixels each way (`out`: 160 × 144
    /// times `scale` squared), each object moved by an offset in fractions of a pixel (to the
    /// nearest of the finer pixels): objects between two places, as the Game Boy's pixels cannot
    /// show them. The background is the screen's, each pixel `scale` × `scale`; which object
    /// covers which, and whether the background does, as at the nearest screen pixel.
    pub fn compose_scaled(&self, offsets: &[(f32, f32); 40], scale: usize, out: &mut [u32]) {
        let s = scale.max(1);
        let (w, h) = (SCREEN_W * s, SCREEN_H * s);
        for y in 0..h {
            let src = &self.under.rgb[(y / s) * SCREEN_W..][..SCREEN_W];
            for (x, p) in out[y * w..][..w].iter_mut().enumerate() {
                *p = src[x / s];
            }
        }
        if self.lcdc & 2 == 0 {
            return;
        }
        let tall = self.lcdc & 4 != 0;
        let height = if tall { 16 } else { 8 };
        let sf = s as f32;
        let mut at = [(0i32, 0i32); 40];
        for (i, a) in at.iter_mut().enumerate() {
            let o = &self.oam[i * 4..i * 4 + 4];
            *a = (
                ((f32::from(o[1]) - 8.0 + offsets[i].0) * sf).round() as i32,
                ((f32::from(o[0]) - 16.0 + offsets[i].1) * sf).round() as i32,
            );
        }
        let span = height * s as i32;
        let mut taken = vec![false; w];
        for r in 0..h as i32 {
            // This row's objects: the first ten in OAM order whose rows cover it (all of them
            // without the limit, as the PPU drew them).
            let mut picked = [0usize; 40];
            let mut n = 0;
            for (i, &(_, y)) in at.iter().enumerate() {
                if r >= y && r < y + span {
                    picked[n] = i;
                    n += 1;
                    if n == 10 && !self.all {
                        break;
                    }
                }
            }
            let picked = &mut picked[..n];
            if self.opri & 1 != 0 {
                picked.sort_by_key(|&i| (self.oam[i * 4 + 1], i));
            }
            taken.fill(false);
            for &i in picked.iter() {
                let o = &self.oam[i * 4..i * 4 + 4];
                let (x, y) = at[i];
                let (mut tile, attr) = (o[2], o[3]);
                let mut row = (r - y) / s as i32;
                if attr & 0x40 != 0 {
                    row = height - 1 - row;
                }
                if tall {
                    tile &= 0xfe;
                }
                let bank = if attr & 8 != 0 { 0x2000 } else { 0 };
                let addr = bank + usize::from(tile) * 16 + row as usize * 2;
                let (lo, hi) = (self.vram[addr], self.vram[addr + 1]);
                for c in 0..8 * s as i32 {
                    let sx = x + c;
                    if !(0..w as i32).contains(&sx) {
                        continue;
                    }
                    let px = c / s as i32;
                    let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                    let color = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
                    let sx = sx as usize;
                    if color == 0 || taken[sx] {
                        continue;
                    }
                    taken[sx] = true;
                    let cover = self.under.cover[(r as usize / s) * SCREEN_W + sx / s];
                    let bg_wins = self.lcdc & 1 != 0
                        && cover & 1 != 0
                        && (cover & 2 != 0 || attr & 0x80 != 0);
                    if !bg_wins {
                        out[r as usize * w + sx] =
                            self.obj_rgb[usize::from(attr & 7) * 4 + usize::from(color)];
                    }
                }
            }
        }
    }
}

/// Each object's step from the frame before to this one, where it is one to draw smoothly: the
/// same attributes (palette, flips, bank; the tile may change, as a walk's frames do: held to
/// the same tile, a fifth of the moves in the first levels lost their step and jerked), on the
/// screen in both, moved and by at most `margin` each way.
pub fn object_steps(last: &[u8; 160], now: &[u8; 160], margin: i32) -> [(i32, i32); 40] {
    let mut out = [(0, 0); 40];
    for (i, o) in out.iter_mut().enumerate() {
        let (a, b) = (&last[i * 4..i * 4 + 4], &now[i * 4..i * 4 + 4]);
        let shown = |o: &[u8]| (1..160).contains(&o[0]) && (1..168).contains(&o[1]);
        if a[3] != b[3] || !shown(a) || !shown(b) {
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

/// Each object's step relative to the view, for moving it between frames over a view that the
/// camera's `camera` step moves itself: its step on the screen plus the camera's. An object that
/// stands in the world then stays with the view (step 0), one the camera follows moves against
/// it; one without a step of its own (new, or another tile) stays where the screen shows it.
/// An entry of a group ([`Anchors`]) takes its group's step in the world, the same for all its
/// entries (matched by their index, a group's parts would tear apart or slide where its next
/// animation frame orders them otherwise); none where the group is new or jumped.
pub fn view_steps(
    last: (&[u8; 160], &Anchors),
    now: (&[u8; 160], &Anchors),
    camera: Option<(i32, i32)>,
    margin: i32,
) -> [(i32, i32); 40] {
    let c = camera.unwrap_or((0, 0));
    let mut out = object_steps(last.0, now.0, margin).map(|d| (d.0 + c.0, d.1 + c.1));
    for (o, a) in out.iter_mut().zip(now.1) {
        let Some((id, x, y)) = *a else { continue };
        let before = last.1.iter().flatten().find(|b| b.0 == id);
        *o = match before {
            // Its step on the screen within the margin, as an entry's.
            Some(&(_, bx, by))
                if (x - bx - c.0).abs() <= margin && (y - by - c.1).abs() <= margin =>
            {
                (x - bx, y - by)
            }
            _ => c,
        };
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
        // Slot 0 moves by (2, -1); slot 1 changes its palette; slot 2 jumps; slot 3 is parked;
        // slot 4 walks on with its next frame's tile.
        a[0..4].copy_from_slice(&[50, 60, 4, 0]);
        b[0..4].copy_from_slice(&[49, 62, 4, 0]);
        a[4..8].copy_from_slice(&[50, 60, 4, 0]);
        b[4..8].copy_from_slice(&[50, 61, 4, 1]);
        a[16..20].copy_from_slice(&[50, 60, 4, 0]);
        b[16..20].copy_from_slice(&[50, 61, 6, 0]);
        a[8..12].copy_from_slice(&[50, 60, 4, 0]);
        b[8..12].copy_from_slice(&[50, 100, 4, 0]);
        b[12..16].copy_from_slice(&[0, 10, 4, 0]);
        let s = object_steps(&a, &b, 8);
        assert_eq!(s[0], (2, -1));
        assert_eq!(s[1], (0, 0));
        assert_eq!(s[2], (0, 0));
        assert_eq!(s[3], (0, 0));
        assert_eq!(s[4], (1, 0));
    }

    #[test]
    fn a_group_moves_as_one_whatever_entries_its_frame_takes() {
        // Two entries of one group (Wario) swap places in OAM as his next frame orders them, the
        // group 3 to the right; a third entry by itself keeps the index's step.
        let mut a = [0u8; 160];
        let mut b = [0u8; 160];
        a[0..4].copy_from_slice(&[50, 60, 4, 0]);
        a[4..8].copy_from_slice(&[50, 68, 6, 0]);
        b[0..4].copy_from_slice(&[50, 71, 8, 0]);
        b[4..8].copy_from_slice(&[50, 63, 10, 0]);
        a[8..12].copy_from_slice(&[90, 90, 2, 1]);
        b[8..12].copy_from_slice(&[91, 90, 2, 1]);
        let mut la: Anchors = [None; 40];
        let mut lb: Anchors = [None; 40];
        la[0] = Some((0, 100, 40));
        la[1] = Some((0, 100, 40));
        lb[0] = Some((0, 103, 40));
        lb[1] = Some((0, 103, 40));
        let camera = Some((1, 0));
        let s = view_steps((&a, &la), (&b, &lb), camera, 8);
        assert_eq!(s[0], (3, 0));
        assert_eq!(s[1], (3, 0), "not the -5 its index gives");
        assert_eq!(s[2], (1, 1), "by its index, with the camera's step");
        // A group new in this frame, or one that jumped, stays where the screen shows it.
        lb[0] = Some((7, 103, 40));
        lb[1] = Some((0, 160, 40));
        let s = view_steps((&a, &la), (&b, &lb), camera, 8);
        assert_eq!((s[0], s[1]), ((1, 0), (1, 0)));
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

    #[test]
    fn objects_between_pixels_on_a_finer_grid() {
        let mut ppu = Ppu::default();
        ppu.lcdc = 0x83;
        let mut vram = [0u8; 0x4000];
        vram[16..32].fill(0xff);
        ppu.oam[0..4].copy_from_slice(&[16 + 10, 8 + 20, 1, 0]);
        let mut under = Under::default();
        under.cover[10 * SCREEN_W + 25] = 3;
        ppu.under = Some(Box::new(under));
        let o = Objects::capture(&ppu, &vram).unwrap();
        let ink = ppu.colors_now().1[3];
        let w = SCREEN_W * 4;
        let mut out = vec![0u32; w * SCREEN_H * 4];
        // Unmoved: the screen's picture, each pixel 4 × 4.
        o.compose_scaled(&[(0.0, 0.0); 40], 4, &mut out);
        let mut plain = vec![0u32; SCREEN_W * SCREEN_H];
        o.compose(&[(0, 0); 40], &mut plain);
        for y in 0..SCREEN_H * 4 {
            for x in 0..w {
                assert_eq!(
                    out[y * w + x],
                    plain[(y / 4) * SCREEN_W + x / 4],
                    "({x}, {y})"
                );
            }
        }
        // Half a pixel to the right: its left edge two fine pixels on, still behind the BG at 25.
        let mut off = [(0.0, 0.0); 40];
        off[0] = (0.5, 0.0);
        o.compose_scaled(&off, 4, &mut out);
        assert_eq!(out[40 * w + 81], 0);
        assert_eq!(out[40 * w + 82], ink);
        assert_eq!(out[40 * w + 4 * 25 + 1], 0, "behind the background");
    }
}
