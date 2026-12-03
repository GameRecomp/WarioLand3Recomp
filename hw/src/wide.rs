// SPDX-License-Identifier: MIT
//! A wider view (docs/PLAN.md M6c): the picture as it is in the middle, around it the background
//! the game would show if the screen were larger, and the objects that reach past the screen's
//! edge.
//!
//! Where the background comes from is the game's business: a [`Cell`] function gives the tile
//! and CGB attributes of any 8 × 8 cell of the world, as the game's own level map holds it, and
//! the view's origin says where in that world the screen is. The tiles' pixels and colours are
//! the PPU's own (VRAM, the palettes as they are at the end of the frame). Objects are drawn
//! beyond the edge only when they also show on the screen: games park the objects they do not
//! use off screen, where a wider view would otherwise find them.

use crate::ppu::{Ppu, Vram};
use crate::{SCREEN_H, SCREEN_W};

/// A cell of the world: (tile number, CGB attributes), or none where nothing is known.
pub type Cell<'a> = &'a dyn Fn(i32, i32) -> Option<(u8, u8)>;

/// The wider picture: `width × height` pixels (`0x00RRGGBB`), the screen at
/// (`inner_x`, `inner_y`).
#[derive(Debug, Clone)]
pub struct Wide {
    pub width: usize,
    pub height: usize,
    pub inner_x: usize,
    pub inner_y: usize,
    pub pixels: Vec<u32>,
    /// The world pixel at the screen's top left, when the game said where the screen is (for
    /// interpolating the camera's motion between frames).
    pub origin: Option<(i32, i32)>,
}

impl Wide {
    /// A view of at least the screen's size, the screen in the middle.
    pub fn new(width: usize, height: usize) -> Wide {
        let width = width.max(SCREEN_W);
        let height = height.max(SCREEN_H);
        Wide {
            width,
            height,
            inner_x: (width - SCREEN_W) / 2,
            inner_y: (height - SCREEN_H) / 2,
            pixels: vec![0; width * height],
            origin: None,
        }
    }

    /// The view's size for an aspect ratio (width / height) and a zoom (1 = the original's
    /// scale, 0.5 = twice as much in each direction), in even pixels.
    pub fn size_for(aspect: f32, zoom: f32) -> (usize, usize) {
        let zoom = zoom.clamp(0.25, 1.0);
        let height = (SCREEN_H as f32 / zoom).round() as usize;
        let width = ((height as f32 * aspect).round() as usize).max(SCREEN_W);
        (width & !1, height & !1)
    }

    fn inside(&self, x: usize, y: usize) -> bool {
        (self.inner_x..self.inner_x + SCREEN_W).contains(&x)
            && (self.inner_y..self.inner_y + SCREEN_H).contains(&y)
    }
}

/// The camera's step from `last` to `now` (world pixels), when it is one to draw smoothly between
/// two frames: it moved, by at most `margin` each way (a larger one is a jump to another room).
pub fn camera_step(
    last: Option<(i32, i32)>,
    now: Option<(i32, i32)>,
    margin: i32,
) -> Option<(i32, i32)> {
    let (o, p) = (now?, last?);
    let d = (o.0 - p.0, o.1 - p.1);
    (d != (0, 0) && d.0.abs() <= margin && d.1.abs() <= margin).then_some(d)
}

/// Where the view is drawn at `t` (0: when the frame begins, 1: its end) of a frame whose camera
/// stepped by `step`: moved back by the part of the step still to come, so `t = 1` is the frame as
/// it is and `t = 0` where the camera was in the frame before.
pub fn step_offset(step: (i32, i32), t: f32) -> (f32, f32) {
    let rest = 1.0 - t.clamp(0.0, 1.0);
    (-rest * step.0 as f32, -rest * step.1 as f32)
}

/// A tile's row of colour indices, `vram` with both banks.
fn tile_row(vram: &Vram, base: usize, attr: u8, row: usize) -> [u8; 8] {
    let bank = if attr & 8 != 0 { 0x2000 } else { 0 };
    let addr = bank + base + row * 2;
    let (lo, hi) = (vram[addr], vram[addr + 1]);
    let mut out = [0u8; 8];
    for (x, o) in out.iter_mut().enumerate() {
        let bit = if attr & 0x20 != 0 { x } else { 7 - x };
        *o = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
    }
    out
}

impl Ppu {
    /// Draws `view`: the picture in its middle; around it, with the screen's top left at world
    /// pixel `origin`, the cells `cell` gives (`border` where it gives none, or everywhere without
    /// an origin), and the objects that cross the screen's edge.
    pub fn draw_wide(
        &self,
        vram: &Vram,
        view: &mut Wide,
        origin: Option<(i32, i32)>,
        cell: Cell<'_>,
        border: u32,
    ) {
        view.origin = origin;
        let (bg_rgb, obj_rgb) = self.colors_now();
        let signed = self.lcdc & 0x10 == 0;
        // Per pixel outside the screen: the BG colour index and whether the BG takes priority.
        let mut bg_index = vec![0u8; view.width * view.height];
        let mut bg_first = vec![false; view.width * view.height];
        for y in 0..view.height {
            for x in 0..view.width {
                let at = y * view.width + x;
                if view.inside(x, y) {
                    let (sx, sy) = (x - view.inner_x, y - view.inner_y);
                    view.pixels[at] = self.picture[sy * SCREEN_W + sx];
                    continue;
                }
                let Some((ox, oy)) = origin else {
                    view.pixels[at] = border;
                    continue;
                };
                let wx = ox + x as i32 - view.inner_x as i32;
                let wy = oy + y as i32 - view.inner_y as i32;
                let Some((tile, attr)) = cell(wx.div_euclid(8), wy.div_euclid(8)) else {
                    view.pixels[at] = border;
                    continue;
                };
                let base = if signed {
                    (0x1000 + i32::from(tile as i8) * 16) as usize
                } else {
                    usize::from(tile) * 16
                };
                let mut row = wy.rem_euclid(8) as usize;
                if attr & 0x40 != 0 {
                    row = 7 - row;
                }
                let i = tile_row(vram, base, attr, row)[wx.rem_euclid(8) as usize];
                view.pixels[at] = bg_rgb[usize::from(attr & 7) * 4 + usize::from(i)];
                bg_index[at] = i;
                bg_first[at] = attr & 0x80 != 0;
            }
        }
        if self.lcdc & 2 == 0 {
            return;
        }
        // Objects across the screen's edge; lower OAM index in front, so drawn last.
        let height = if self.lcdc & 4 != 0 { 16 } else { 8 };
        for i in (0..40).rev() {
            let o = &self.oam[i * 4..i * 4 + 4];
            let (sy, sx) = (i32::from(o[0]) - 16, i32::from(o[1]) - 8);
            let on_screen =
                sx < SCREEN_W as i32 && sx + 8 > 0 && sy < SCREEN_H as i32 && sy + height > 0;
            let past_edge =
                sx < 0 || sx + 8 > SCREEN_W as i32 || sy < 0 || sy + height > SCREEN_H as i32;
            if !on_screen || !past_edge {
                continue;
            }
            let (tile, attr) = (o[2], o[3]);
            let tile = if height == 16 { tile & 0xfe } else { tile };
            for r in 0..height {
                let y = view.inner_y as i32 + sy + r;
                if y < 0 || y >= view.height as i32 {
                    continue;
                }
                let row = if attr & 0x40 != 0 { height - 1 - r } else { r } as usize;
                let indices = tile_row(vram, usize::from(tile) * 16, attr, row);
                for (c, &ci) in indices.iter().enumerate() {
                    let x = view.inner_x as i32 + sx + c as i32;
                    if ci == 0 || x < 0 || x >= view.width as i32 {
                        continue;
                    }
                    let (x, y) = (x as usize, y as usize);
                    if view.inside(x, y) {
                        continue;
                    }
                    let at = y * view.width + x;
                    let behind = self.lcdc & 1 != 0 && (attr & 0x80 != 0 || bg_first[at]);
                    if behind && bg_index[at] != 0 {
                        continue;
                    }
                    view.pixels[at] = obj_rgb[usize::from(attr & 7) * 4 + usize::from(ci)];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_steps() {
        assert_eq!(
            camera_step(Some((10, 20)), Some((12, 19)), 8),
            Some((2, -1))
        );
        assert_eq!(
            camera_step(Some((10, 20)), Some((10, 20)), 8),
            None,
            "still"
        );
        assert_eq!(
            camera_step(Some((10, 20)), Some((19, 20)), 8),
            None,
            "a jump"
        );
        assert_eq!(camera_step(None, Some((10, 20)), 8), None);
        assert_eq!(camera_step(Some((10, 20)), None, 8), None);
        assert_eq!(step_offset((3, -2), 1.0), (0.0, 0.0));
        assert_eq!(step_offset((3, -2), 0.0), (-3.0, 2.0));
        assert_eq!(step_offset((4, 0), 0.5), (-2.0, 0.0));
        assert_eq!(step_offset((4, 0), 7.0), (0.0, 0.0), "clamped");
    }

    #[test]
    fn sizes() {
        assert_eq!(Wide::size_for(160.0 / 144.0, 1.0), (160, 144));
        assert_eq!(Wide::size_for(16.0 / 9.0, 1.0), (256, 144));
        assert_eq!(Wide::size_for(21.0 / 9.0, 1.0), (336, 144));
        assert_eq!(Wide::size_for(16.0 / 9.0, 0.5), (512, 288));
        let w = Wide::new(256, 144);
        assert_eq!((w.inner_x, w.inner_y), (48, 0));
    }

    #[test]
    fn the_screen_is_in_the_middle_as_it_is_and_the_world_around_it() {
        let mut ppu = Ppu::default();
        for (i, p) in ppu.picture.iter_mut().enumerate() {
            *p = i as u32;
        }
        let mut vram = [0u8; 0x4000];
        // Tile 1 (unsigned addressing): every pixel colour 3.
        ppu.lcdc = 0x91;
        vram[16..32].fill(0xff);
        let mut view = Wide::new(256, 160);
        let cell = |cx: i32, _cy: i32| (cx < 0).then_some((1u8, 0u8));
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &cell, 0xdead);
        let (bg, _) = ppu.colors_now();
        for y in 0..view.height {
            for x in 0..view.width {
                let p = view.pixels[y * view.width + x];
                if view.inside(x, y) {
                    let (sx, sy) = (x - view.inner_x, y - view.inner_y);
                    assert_eq!(p, (sy * SCREEN_W + sx) as u32);
                } else if x < view.inner_x {
                    assert_eq!(p, bg[3], "left of the screen: world x < 0");
                } else {
                    assert_eq!(p, 0xdead, "no cell: the border");
                }
            }
        }
    }
}
