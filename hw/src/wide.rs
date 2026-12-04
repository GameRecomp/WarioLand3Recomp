// SPDX-License-Identifier: MIT
//! A wider view (docs/PLAN.md M6c): the picture as it is in the middle, around it the background
//! the game would show if the screen were larger, and the objects that reach past the screen's
//! edge.
//!
//! Where the background comes from is the game's business: a [`Cell`] function gives the tile
//! and CGB attributes of any 8 × 8 cell of the world, as the game's own level map holds it, and
//! the view's origin says where in that world the screen is. The tiles' pixels and colours are
//! the PPU's own (VRAM, the palettes as they are at the end of the frame). OAM's objects are drawn
//! beyond the edge only when they also show on the screen: games park the objects they do not
//! use off screen, where a wider view would otherwise find them. Objects wholly beyond the
//! screen come from the game module, which reads them from the game's own object table
//! ([`Sprite`]).

use crate::ppu::{Ppu, Vram};
use crate::tiles::{self, TileFrame, TileKey};
use crate::{SCREEN_H, SCREEN_W};

/// A cell of the world: (tile number, CGB attributes), or none where nothing is known.
pub type Cell<'a> = &'a dyn Fn(i32, i32) -> Option<(u8, u8)>;

/// An object the game would draw beyond the screen, in screen pixels (its top left; OAM's
/// position less 16 and 8) with OAM's tile and attributes. OAM's 8-bit positions cannot place
/// objects far beyond the screen, so a game module that knows the game's own object table gives
/// them ([`Ppu::draw_wide`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sprite {
    pub x: i32,
    pub y: i32,
    pub tile: u8,
    pub attr: u8,
}

/// The wider picture: `width × height` pixels (`0x00RRGGBB`), the screen at
/// (`inner_x`, `inner_y`).
/// An object followed beside the screen: OAM's x last frame (8 bits, as the hardware has it),
/// where the view put it (screen x, any size: beside the screen OAM's x cannot say on which side
/// an object is), how fast it moved (pixels a frame, averaged) and for how many frames it has not.
#[derive(Debug, Clone, Copy)]
struct Track {
    raw: i32,
    x: f32,
    tile: u8,
    speed: f32,
    still: u8,
    /// How far it moved this frame (pixels).
    moved: f32,
    /// Standing beside the screen after moving, drifting on in the view only.
    drifting: bool,
}

/// Frames an object that moved may stand beside the screen before the view takes it for left
/// there by the game (which stops moving what it cannot show) and lets it drift on.
const STILL_FRAMES: u8 = 4;

/// Where an object is in the view (screen x), OAM's x (`raw`, the screen x it gives the hardware,
/// -8..248) followed from the last frame:
///
/// - on the screen, the hardware's place;
/// - beside it, the last place moved on by the step OAM's x took, so an object leaving the screen
///   leaves and does not wrap to the other side (that is [`switch_sides`]' business, for whole
///   objects);
/// - standing beside the screen after moving: drifting on at its speed (the game stops moving
///   what it cannot show; the title's clouds would stand at its edge);
/// - first seen beside the screen: where the hardware has it (the plane waiting to the right).
fn follow(last: Option<Track>, raw: i32, tile: u8) -> Track {
    let fresh = Track {
        raw,
        x: raw as f32,
        tile,
        speed: 0.0,
        still: 0,
        moved: 0.0,
        drifting: false,
    };
    let Some(t) = last.filter(|t| t.tile == tile) else {
        return fresh;
    };
    // The step, the shorter way round OAM's 256; a jump is a new object.
    let step = (raw - t.raw + 128).rem_euclid(256) - 128;
    if step.abs() > 16 {
        return fresh;
    }
    let still = if step == 0 {
        t.still.saturating_add(1)
    } else {
        0
    };
    // The speed from the moves only: a step over the frames since the last one (a pixel every
    // other frame is half a pixel a frame).
    let speed = if step == 0 {
        t.speed
    } else {
        0.7 * t.speed + 0.3 * step as f32 / (f32::from(t.still) + 1.0)
    };
    let drifting = still > STILL_FRAMES && speed.abs() >= 0.2;
    let track = |x: f32| Track {
        raw,
        x,
        tile,
        speed,
        still,
        moved: x - t.x,
        drifting,
    };
    if raw < SCREEN_W as i32 && raw + 8 > 0 {
        return track(raw as f32);
    }
    let moved = if drifting { speed } else { step as f32 };
    track(t.x + moved)
}

/// One object of OAM followed beside the screen, for [`switch_sides`]: its place and row.
#[derive(Debug, Clone, Copy)]
struct Part {
    x: f32,
    y: i32,
    moved: f32,
    on_screen: bool,
    /// Only drifting on (the game stopped it beside the screen): it leaves, never comes back on
    /// the other side, where the screen would not show it.
    drifting: bool,
}

/// Puts whole objects on the other side of OAM's 256 where they belong there: an object (the
/// parts near each other that move alike: a cloud is three, the plane thirteen) gone out of the
/// view on one side, every part of it, comes in from the other if it moves that way (a cloud out
/// to the right comes in from the left). Never one with a part on the screen: the intro's plane
/// flying out to the right is removed by the game while a part still shows, and stays to the
/// right until then. `view`: the screen x the view shows, `left..right`.
fn switch_sides(parts: &mut [Part], view: (i32, i32)) {
    let n = parts.len();
    // Groups: parts within 16 pixels across and 24 down of each other, moving the same way.
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    for a in 0..n {
        for b in a + 1..n {
            let (p, q) = (parts[a], parts[b]);
            if (p.x - q.x).abs() <= 16.0
                && (p.y - q.y).abs() <= 24
                && p.moved.signum() == q.moved.signum()
            {
                let (ra, rb) = (root(&mut group, a), root(&mut group, b));
                group[ra] = rb;
            }
        }
    }
    let shown = |x: f32| x + 8.0 > view.0 as f32 && x < view.1 as f32;
    let other = |x: f32| {
        if x >= SCREEN_W as f32 {
            x - 256.0
        } else {
            x + 256.0
        }
    };
    let nearing = |p: &Part| {
        let o = other(p.x);
        (o < 0.0 && p.moved > 0.0) || (o >= SCREEN_W as f32 && p.moved < 0.0)
    };
    for g in 0..n {
        let members: Vec<usize> = (0..n).filter(|&i| root(&mut group, i) == g).collect();
        if members.is_empty() {
            continue;
        }
        let switch = members.iter().all(|&i| {
            let p = &parts[i];
            !p.on_screen && !p.drifting && !shown(p.x) && nearing(p)
        });
        if switch {
            for &i in &members {
                parts[i].x = other(parts[i].x);
            }
        }
    }
}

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
    /// Draw objects wholly beside the screen (at its height) from OAM: on screens without the
    /// game's map, where OAM's places are the hardware's (in levels the game module draws objects
    /// beyond the screen from the game's table, OAM's x there being the game's 8 bits, which
    /// cannot tell left of the screen from right).
    pub objects_beside: bool,
    /// With `objects_beside`: each OAM slot's object as it was followed last frame.
    track: [Option<Track>; 40],
    /// The view's tile layer, when the PPU records the screen's: that one in the middle, the
    /// world's cells and the objects past the edge around it (so smoothing and packs reach the
    /// surroundings).
    pub tiles: Option<TileFrame>,
    /// The frame's objects and the background under them, when the host asked for them (to
    /// move each between frames, [`crate::objects`]).
    pub objects: Option<crate::objects::Objects>,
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
            objects_beside: false,
            track: [None; 40],
            tiles: None,
            objects: None,
        }
    }

    /// The view's size for an aspect ratio (width / height) and a zoom (1 = the original's
    /// scale, 0.5 = twice as much in each direction), in even pixels: wider than the screen at
    /// its height, or, for a shape taller than the screen's (a window drawn up high), taller at
    /// its width.
    pub fn size_for(aspect: f32, zoom: f32) -> (usize, usize) {
        let zoom = zoom.clamp(0.25, 1.0);
        let screen = SCREEN_W as f32 / SCREEN_H as f32;
        let (width, height) = if aspect >= screen {
            let height = (SCREEN_H as f32 / zoom).round() as usize;
            (
                ((height as f32 * aspect).round() as usize).max(SCREEN_W),
                height,
            )
        } else {
            let width = (SCREEN_W as f32 / zoom).round() as usize;
            (
                width,
                ((width as f32 / aspect.max(0.1)).round() as usize).max(SCREEN_H),
            )
        };
        (width & !1, height & !1)
    }

    /// The world pixel at the view's top left (the screen's less its place in the view): what
    /// moves the view between frames, the screen's own motion where it lies off the middle.
    pub fn view_origin(&self) -> Option<(i32, i32)> {
        self.origin
            .map(|(x, y)| (x - self.inner_x as i32, y - self.inner_y as i32))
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

/// The tile at `base` (bank by `attr`) with colours `colors`, as the tile layer names it.
fn tile_key(vram: &Vram, base: usize, attr: u8, colors: &[u32], transparent: bool) -> TileKey {
    let bank = if attr & 8 != 0 { 0x2000 } else { 0 };
    let mut data = [0u8; 16];
    data.copy_from_slice(&vram[bank + base..bank + base + 16]);
    let mut c = [0u32; 4];
    c.copy_from_slice(&colors[..4]);
    TileKey {
        data,
        colors: c,
        transparent,
    }
}

/// The cells of a line kept for the lines after (a view up to 8 × 256 pixels wide keeps all).
const CELLS: usize = 256;

/// A cell looked up: its place (x, y) and its tile, attributes and the layer's number for it
/// (none: no world there).
type KnownCell = (i32, i32, Option<(u8, u8, u16)>);

/// What the view's drawing keeps per pixel outside the screen for the objects drawn over it.
#[derive(Default)]
struct Scratch {
    bg_index: Vec<u8>,
    bg_first: Vec<bool>,
    bar: Vec<bool>,
}

thread_local! {
    /// The buffers of the last view drawn, used again (a view is drawn each frame).
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::default();
}

/// A cell of the view looked at: (its place, texel row), its attributes, its decoded row and
/// the tile layer's number for it.
type LastCell = ((i32, i32, usize), u8, [u8; 8], u16);

/// Where a BG tile's pixels start in a VRAM bank: tile numbers signed from 0x1000 (LCDC bit 4
/// clear) or unsigned from 0.
fn tile_base(signed: bool, tile: u8) -> usize {
    if signed {
        (0x1000 + i32::from(tile as i8) * 16) as usize
    } else {
        usize::from(tile) * 16
    }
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
    /// an origin), the game's `sprites` (front first) and over them the objects in OAM that
    /// cross the screen's edge.
    pub fn draw_wide(
        &self,
        vram: &Vram,
        view: &mut Wide,
        origin: Option<(i32, i32)>,
        cell: Cell<'_>,
        sprites: &[Sprite],
        border: u32,
    ) {
        view.origin = origin;
        let (bg_rgb, obj_rgb) = self.colors_now();
        // The tile layer, begun with the screen's tiles in the screen's order (so its sources
        // keep their numbers in the middle).
        let mut layer = match (&self.tiles, view.tiles.take()) {
            (Some(screen), old) if screen.valid => {
                let mut l = match old {
                    Some(l) if (l.width, l.height) == (view.width, view.height) => l,
                    _ => TileFrame::new(view.width, view.height),
                };
                l.clear();
                for &k in &screen.tiles {
                    l.id(k);
                }
                Some((l, &**screen))
            }
            _ => None,
        };
        let signed = self.lcdc & 0x10 == 0;
        // The window (a status bar, a menu) covers the screen from WY down: beside it and below
        // the screen the world does not go on, so the view has the border there.
        let window_top = if self.lcdc & 0x20 != 0 && self.wy < SCREEN_H as u8 && self.wx <= 166 {
            Some(i32::from(self.wy))
        } else {
            None
        };
        // Per pixel outside the screen: the BG colour index and whether the BG takes priority,
        // and the bars (no world there: nothing is drawn over them, no object, no tile). Kept
        // between frames (no allocation): every pixel outside the screen is written below, and
        // the objects read only those.
        let mut scratch = SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut()));
        let n = view.width * view.height;
        scratch.bg_index.resize(n, 0);
        scratch.bg_first.resize(n, false);
        scratch.bar.resize(n, false);
        let Scratch {
            bg_index,
            bg_first,
            bar,
        } = &mut scratch;
        // The cell last looked at (its place and texel row), its attributes, decoded row
        // and the layer's number for it: a cell is 8 pixels of a line, so most pixels reuse it.
        let mut last: Option<LastCell> = None;
        // The cells of the lines being drawn, by their x (the world's cell rows change every 8
        // lines, or where lines scroll apart: then a cell is looked up again).
        let mut cells: [Option<KnownCell>; CELLS] = [None; CELLS];
        let (width, ix, iy) = (view.width, view.inner_x, view.inner_y);
        for y in 0..view.height {
            let row_at = y * width;
            let sy = y as i32 - iy as i32;
            // The screen's part of the line, as it is.
            let on_screen = (0..SCREEN_H as i32).contains(&sy);
            if on_screen {
                let sy = sy as usize;
                view.pixels[row_at + ix..row_at + ix + SCREEN_W]
                    .copy_from_slice(&self.picture[sy * SCREEN_W..(sy + 1) * SCREEN_W]);
                if let Some((l, screen)) = &mut layer {
                    l.bg[row_at + ix..row_at + ix + SCREEN_W]
                        .copy_from_slice(&screen.bg[sy * SCREEN_W..(sy + 1) * SCREEN_W]);
                    l.obj[row_at + ix..row_at + ix + SCREEN_W]
                        .copy_from_slice(&screen.obj[sy * SCREEN_W..(sy + 1) * SCREEN_W]);
                }
            }
            // The rest of the line: all of it, or left and right of the screen.
            let parts = if on_screen {
                [(0, ix), (ix + SCREEN_W, width)]
            } else {
                [(0, width), (width, width)]
            };
            let Some((ox, oy)) = origin.filter(|_| window_top.is_none_or(|t| sy < t)) else {
                for &(from, to) in &parts {
                    view.pixels[row_at + from..row_at + to].fill(border);
                    bar[row_at + from..row_at + to].fill(true);
                    // No tile here: the bar under the layer shows.
                    if let Some((l, _)) = &mut layer {
                        l.bg[row_at + from..row_at + to].fill(tiles::NONE);
                    }
                }
                continue;
            };
            // The line's own scroll against the frame's (raster effects scroll lines apart,
            // the title's sky, hills and forest each at its speed): the nearest line's, at
            // its start to the left, its end to the right.
            let (start, end, line_y) = self.line_scroll(sy.clamp(0, SCREEN_H as i32 - 1) as usize);
            let dx_left = i32::from(start.wrapping_sub(self.scx) as i8);
            let dx_right = i32::from(end.wrapping_sub(self.scx) as i8);
            let half = ix as i32 + SCREEN_W as i32 / 2;
            let dy = i32::from(line_y.wrapping_sub(self.scy) as i8);
            let wy = oy + dy + sy;
            let (cell_y, texel_y) = (wy.div_euclid(8), wy.rem_euclid(8) as usize);
            for &(from, to) in &parts {
                // A run of pixels at a time: those of one cell (and one side's scroll).
                let mut x = from;
                while x < to {
                    let dx = if (x as i32) < half { dx_left } else { dx_right };
                    let wx = ox + dx + x as i32 - ix as i32;
                    let col = wx.rem_euclid(8) as usize;
                    let mut len = (8 - col).min(to - x);
                    if (x as i32) < half {
                        len = len.min((half - x as i32) as usize);
                    }
                    let at = row_at + x;
                    x += len;
                    let place = (wx.div_euclid(8), cell_y, texel_y);
                    let (attr, texels, id) = match last {
                        Some((p, attr, texels, id)) if p == place => (attr, texels, id),
                        _ => {
                            // The cell and its tile's number, once for its 8 lines.
                            let slot = place.0.rem_euclid(CELLS as i32) as usize;
                            let known = match cells[slot] {
                                Some((cx, cy, c)) if (cx, cy) == (place.0, place.1) => c,
                                _ => {
                                    let c = cell(place.0, place.1).map(|(tile, attr)| {
                                        let base = tile_base(signed, tile);
                                        let pal = usize::from(attr & 7) * 4;
                                        let id = match &mut layer {
                                            Some((l, _)) => l.id(tile_key(
                                                vram,
                                                base,
                                                attr,
                                                &bg_rgb[pal..],
                                                false,
                                            )),
                                            None => 0,
                                        };
                                        (tile, attr, id)
                                    });
                                    cells[slot] = Some((place.0, place.1, c));
                                    c
                                }
                            };
                            let Some((tile, attr, id)) = known else {
                                last = None;
                                view.pixels[at..at + len].fill(border);
                                bar[at..at + len].fill(true);
                                if let Some((l, _)) = &mut layer {
                                    l.bg[at..at + len].fill(tiles::NONE);
                                }
                                continue;
                            };
                            let base = tile_base(signed, tile);
                            let row = if attr & 0x40 != 0 {
                                7 - place.2
                            } else {
                                place.2
                            };
                            let texels = tile_row(vram, base, attr, row);
                            last = Some((place, attr, texels, id));
                            (attr, texels, id)
                        }
                    };
                    let pal = &bg_rgb[usize::from(attr & 7) * 4..][..4];
                    let first = attr & 0x80 != 0;
                    let texels = &texels[col..col + len];
                    for (k, &i) in texels.iter().enumerate() {
                        view.pixels[at + k] = pal[usize::from(i)];
                        bg_index[at + k] = i;
                    }
                    bar[at..at + len].fill(false);
                    bg_first[at..at + len].fill(first);
                    if let Some((l, _)) = &mut layer {
                        let row = if attr & 0x40 != 0 {
                            7 - place.2
                        } else {
                            place.2
                        };
                        for k in 0..len {
                            let c = col + k;
                            let tx = if attr & 0x20 != 0 { 7 - c } else { c };
                            l.bg[at + k] = tiles::pack(id, tx as u8, row as u8);
                        }
                    }
                }
            }
        }
        let finish = |view: &mut Wide, layer: Option<(TileFrame, &TileFrame)>, scratch: Scratch| {
            view.tiles = layer.map(|(l, _)| l);
            SCRATCH.with(|s| *s.borrow_mut() = scratch);
        };
        if self.lcdc & 2 == 0 {
            finish(view, layer, scratch);
            return;
        }
        let height = if self.lcdc & 4 != 0 { 16 } else { 8 };
        let objects_beside = view.objects_beside;
        let last_tracks = std::mem::replace(&mut view.track, [None; 40]);
        let mut track = [None; 40];
        let mut claimed = [false; 40];
        // Objects beside the screen (and across its edge), followed: drawn after the loop.
        let mut beside: Vec<(usize, Part, (u8, u8))> = Vec::new();
        let shown_x = (
            -(view.inner_x as i32),
            view.width as i32 - view.inner_x as i32,
        );
        let mut draw = |sx: i32, sy: i32, tile: u8, attr: u8| {
            let tile = if height == 16 { tile & 0xfe } else { tile };
            for r in 0..height {
                let y = view.inner_y as i32 + sy + r;
                if y < 0 || y >= view.height as i32 {
                    continue;
                }
                let row = if attr & 0x40 != 0 { height - 1 - r } else { r } as usize;
                let indices = tile_row(vram, usize::from(tile) * 16, attr, row);
                let pal = usize::from(attr & 7) * 4;
                // The 8 × 8 tile this row belongs to, for the tile layer.
                let id = layer.as_mut().map(|(l, _)| {
                    let base = (usize::from(tile) + row / 8) * 16;
                    l.id(tile_key(vram, base, attr, &obj_rgb[pal..], true))
                });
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
                    if bar[at] {
                        continue;
                    }
                    let behind = self.lcdc & 1 != 0 && (attr & 0x80 != 0 || bg_first[at]);
                    if behind && bg_index[at] != 0 {
                        continue;
                    }
                    view.pixels[at] = obj_rgb[pal + usize::from(ci)];
                    if let (Some((l, _)), Some(id)) = (&mut layer, id) {
                        let tx = if attr & 0x20 != 0 { 7 - c } else { c };
                        l.obj[at] = tiles::pack(id, tx as u8, (row % 8) as u8);
                    }
                }
            }
        };
        // The game's objects beyond the screen, front first, so drawn last; behind OAM's.
        for s in sprites.iter().rev() {
            draw(s.x, s.y, s.tile, s.attr);
        }
        // Objects across the screen's edge, and (with `objects_beside`) those wholly beside it at
        // the screen's height (a cloud or a plane coming in); lower OAM index in front, so drawn
        // last. Not those beside it at OAM's y 0 or x 0: games park the objects they do not use
        // there (and one past x 255 wraps to 0), and none wholly above or below the screen,
        // where they park too.
        for i in (0..40).rev() {
            let o = &self.oam[i * 4..i * 4 + 4];
            let (sy, raw) = (i32::from(o[0]) - 16, i32::from(o[1]) - 8);
            let rows = sy < SCREEN_H as i32 && sy + height > 0;
            let columns = raw < SCREEN_W as i32 && raw + 8 > 0;
            let past_edge =
                raw < 0 || raw + 8 > SCREEN_W as i32 || sy < 0 || sy + height > SCREEN_H as i32;
            let across = columns && past_edge;
            if !objects_beside || !rows || o[0] == 0 {
                if rows && across {
                    draw(raw, sy, o[2], o[3]);
                }
                continue;
            }
            // Followed from the last frame: its own slot's object, else the nearest left over of
            // the same tile (games move objects between OAM's slots). A new one at OAM's x 0 is
            // parked, or wrapped.
            let near = |t: &Track| {
                let d = (raw - t.raw + 128).rem_euclid(256) - 128;
                (t.tile == o[2] && d.abs() <= 16).then_some(d.abs())
            };
            let pick = if !claimed[i] && last_tracks[i].as_ref().and_then(near).is_some() {
                Some(i)
            } else {
                (0..40)
                    .filter(|&j| !claimed[j])
                    .filter_map(|j| last_tracks[j].as_ref().and_then(near).map(|d| (d, j)))
                    .min()
                    .map(|(_, j)| j)
            };
            if let Some(j) = pick {
                claimed[j] = true;
            }
            let last = pick.and_then(|j| last_tracks[j]);
            let parked = last.is_none() && o[1] == 0 && !columns;
            if parked {
                track[i] = None;
                continue;
            }
            let t = follow(last, raw, o[2]);
            track[i] = Some(t);
            if across || !columns {
                beside.push((
                    i,
                    Part {
                        x: t.x,
                        y: sy,
                        moved: t.moved,
                        on_screen: columns,
                        drifting: t.drifting,
                    },
                    (o[2], o[3]),
                ));
            }
        }
        // Whole objects to the other side where they belong there, then drawn in OAM's order.
        let mut parts: Vec<Part> = beside.iter().map(|b| b.1).collect();
        switch_sides(&mut parts, shown_x);
        for ((i, _, (tile, attr)), p) in beside.iter().zip(&parts) {
            if let Some(t) = &mut track[*i] {
                t.x = p.x;
            }
            draw(p.x.round() as i32, p.y, *tile, *attr);
        }
        view.track = track;
        finish(view, layer, scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_drawn_on_the_bars() {
        // An object across the screen's left edge, the world beyond it unknown: the part past
        // the edge stays the border, in the picture and in the tile layer.
        let mut ppu = Ppu::default();
        ppu.lcdc = 0x93; // BG and objects on, unsigned tiles
        ppu.set_tile_layer(true);
        let mut vram = [0u8; 0x4000];
        vram[16..32].fill(0xff); // tile 1: colour 3 everywhere
        ppu.oam[..4].copy_from_slice(&[16 + 20, 4, 1, 0]); // at x -4, y 20
        let mut view = Wide::new(200, 144);
        let none = |_: i32, _: i32| None;
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &none, &[], 0xdead);
        for y in 20..28 {
            for x in view.inner_x - 4..view.inner_x {
                assert_eq!(view.pixels[y * view.width + x], 0xdead, "({x}, {y})");
            }
        }
    }

    #[test]
    fn objects_followed_beside_the_screen() {
        let run = |raws: &[i32], tile: u8| -> Vec<i32> {
            let mut t: Option<Track> = None;
            raws.iter()
                .map(|&raw| {
                    let n = follow(t, raw, tile);
                    t = Some(n);
                    n.x.round() as i32
                })
                .collect()
        };
        // A cloud moving right leaves to the right, on and on (the other side is for whole
        // objects, `switch_sides`), and is where the hardware has it once on the screen again.
        let raws: Vec<i32> = (150..=247).chain(-8..=4).collect();
        let xs = run(&raws, 86);
        // (Beside the screen up to raw -8, OAM's 0: 99 frames, the last at 248.)
        assert!(xs[..99].windows(2).all(|w| w[1] == w[0] + 1), "{xs:?}");
        assert_eq!(xs[98], 248);
        assert_eq!(
            *xs.last().unwrap(),
            4,
            "on screen again: the hardware's place"
        );
        // A plane first seen at the right, waiting, then flying in: stays at the right.
        let plane = [227, 227, 227, 227, 227, 227, 227, 220, 210, 190, 170];
        assert_eq!(run(&plane, 18), plane.to_vec());
        // A cloud the game stops just beside the screen drifts on out of the view.
        let mut stop: Vec<i32> = (140..=176).collect();
        stop.extend([176; 60]);
        let xs = run(&stop, 86);
        assert!(*xs.last().unwrap() > 208, "{:?}", &xs[xs.len() - 5..]);
        // One that stood longer than its counter counts, then moves again (no overflow).
        let mut long: Vec<i32> = vec![176; 300];
        long.extend(177..=190);
        assert_eq!(*run(&long, 86).last().unwrap(), 190);
        // One moving a pixel every other frame does not count as standing.
        let slow: Vec<i32> = (0..40).map(|i| 170 + i / 2).collect();
        let xs = run(&slow, 92);
        assert_eq!(*xs.last().unwrap(), 170 + 39 / 2);
    }

    #[test]
    fn whole_objects_switch_sides() {
        let view = (-48, 208);
        let part = |x: f32, y: i32, on_screen: bool| Part {
            x,
            y,
            moved: 1.0,
            on_screen,
            drifting: false,
        };
        // A cloud of three, all out of the view to the right, moving right: in from the left.
        let mut cloud = [
            part(208.0, 20, false),
            part(216.0, 20, false),
            part(224.0, 20, false),
        ];
        switch_sides(&mut cloud, view);
        assert_eq!(cloud.map(|p| p.x), [-48.0, -40.0, -32.0]);
        // A cloud the game stopped, only drifting out of the view: it stays gone (the screen
        // would not show it when it got there).
        let mut drifting = cloud.map(|p| Part {
            x: p.x + 256.0,
            drifting: true,
            ..p
        });
        switch_sides(&mut drifting, view);
        assert_eq!(drifting.map(|p| p.x), [208.0, 216.0, 224.0]);
        // Two of three out of the view: the cloud stays to the right.
        let mut half = [
            part(200.0, 20, false),
            part(208.0, 20, false),
            part(216.0, 20, false),
        ];
        switch_sides(&mut half, view);
        assert_eq!(half.map(|p| p.x), [200.0, 208.0, 216.0]);
        // The plane flying out to the right (its parts side by side, two rows) with a part still
        // on the screen: stays, all of it.
        let mut plane: Vec<Part> = (0..9)
            .flat_map(|k| {
                let x = 152.0 + 8.0 * k as f32;
                [part(x, 60, k == 0), part(x, 76, k == 0)]
            })
            .collect();
        let before: Vec<f32> = plane.iter().map(|p| p.x).collect();
        switch_sides(&mut plane, view);
        assert_eq!(plane.iter().map(|p| p.x).collect::<Vec<_>>(), before);
    }

    #[test]
    fn objects_beside_the_screen_are_drawn_parked_ones_not() {
        let mut ppu = Ppu::default();
        ppu.lcdc = 0x93;
        let mut vram = [0u8; 0x4000];
        vram[16..32].fill(0xff); // tile 1: colour 3 everywhere
                                 // Beside the screen to the right at its height (coming in); parked at y 0; at x 0.
        ppu.oam[..4].copy_from_slice(&[16 + 40, 8 + 170, 1, 0]);
        ppu.oam[4..8].copy_from_slice(&[0, 8 + 170, 1, 0]);
        ppu.oam[8..12].copy_from_slice(&[16 + 80, 0, 1, 0]);
        let mut view = Wide::new(256, 144);
        view.objects_beside = true;
        let sky = |_: i32, _: i32| Some((0u8, 0u8));
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &sky, &[], 0);
        let (bg, obj) = ppu.colors_now();
        let at = |sx: i32, sy: i32| {
            let x = (view.inner_x as i32 + sx) as usize;
            view.pixels[(view.inner_y as i32 + sy) as usize * view.width + x]
        };
        assert_eq!(at(172, 42), obj[3], "coming in from the right");
        assert_eq!(at(-6, 82), bg[0], "at x 0: parked or wrapped");
    }

    #[test]
    fn beside_and_below_the_window_is_the_border() {
        let mut ppu = Ppu::default();
        ppu.lcdc = 0xb1; // window on
        ppu.wy = 128;
        ppu.wx = 7;
        let vram = [0u8; 0x4000];
        let mut view = Wide::new(200, 160);
        let cell = |_: i32, _: i32| Some((0u8, 0u8));
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &cell, &[], 0xdead);
        let (bg, _) = ppu.colors_now();
        for y in 0..view.height {
            let x = 0;
            let p = view.pixels[y * view.width + x];
            let sy = y as i32 - view.inner_y as i32;
            if sy < 128 {
                assert_eq!(p, bg[0], "row {y}: the world");
            } else {
                assert_eq!(p, 0xdead, "row {y}: beside or below the window");
            }
        }
    }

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
        assert_eq!(
            Wide::size_for(1.0, 1.0),
            (160, 160),
            "a window taller than the screen"
        );
        assert_eq!(Wide::size_for(0.5, 0.5), (320, 640));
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
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &cell, &[], 0xdead);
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

    #[test]
    fn the_games_sprites_are_drawn_beyond_the_screen_not_on_it() {
        let mut ppu = Ppu::default();
        // BG and objects on, 8 × 8 objects; object palette 1's colour 1 red.
        ppu.lcdc = 0x83;
        ppu.ocps = 0x80 | (8 + 2);
        ppu.write_ocpd(0x1f);
        ppu.write_ocpd(0x00);
        let mut vram = [0u8; 0x4000];
        // Tile 2: every pixel colour 1.
        vram[32..48].copy_from_slice(&[0xff, 0x00].repeat(8));
        let mut view = Wide::new(256, 144);
        let cell = |_: i32, _: i32| Some((0u8, 0u8));
        // One far left of the screen (OAM could not place it), one half on the screen.
        let sprites = [
            Sprite {
                x: -40,
                y: 20,
                tile: 2,
                attr: 1,
            },
            Sprite {
                x: 156,
                y: 50,
                tile: 2,
                attr: 1,
            },
        ];
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &cell, &sprites, 0xdead);
        let (bg, obj) = ppu.colors_now();
        assert_ne!(obj[4 + 1], bg[0]);
        let at = |x: i32, y: i32| {
            view.pixels[(y as usize) * view.width + (x + view.inner_x as i32) as usize]
        };
        for y in 20..28 {
            for x in -40..-32 {
                assert_eq!(at(x, y), obj[4 + 1], "({x}, {y})");
            }
        }
        for y in 50..58 {
            assert_eq!(at(160, y), obj[4 + 1], "beyond the edge");
            assert_eq!(
                at(158, y),
                ppu.picture[y as usize * SCREEN_W + 158],
                "the screen as it is"
            );
        }
        assert_ne!(at(-41, 20), obj[4 + 1]);
    }

    #[test]
    fn the_tile_layer_covers_the_view() {
        let mut ppu = Ppu::default();
        ppu.lcdc = 0x91;
        let mut vram = [0u8; 0x4000];
        // Tile 1: rows alternating colours 1 and 2 (so flips and rows show).
        for r in 0..8 {
            vram[16 + r * 2] = if r % 2 == 0 { 0xff } else { 0 };
            vram[16 + r * 2 + 1] = if r % 2 == 0 { 0 } else { 0xff };
        }
        // The screen's layer: every pixel texel (3, 5) of one tile.
        let mut screen = TileFrame::default();
        screen.clear();
        let key = TileKey {
            data: [0x5a; 16],
            colors: [1, 2, 3, 4],
            transparent: false,
        };
        let id = screen.id(key);
        screen.bg.fill(tiles::pack(id, 3, 5));
        ppu.tiles = Some(Box::new(screen));
        let mut view = Wide::new(200, 160);
        // World cells left of x = 0 hold tile 1 flipped vertically; the rest has none.
        let cell = |cx: i32, _cy: i32| (cx < 0).then_some((1u8, 0x40u8));
        ppu.draw_wide(&vram, &mut view, Some((0, 0)), &cell, &[], 0xdead);
        let layer = view.tiles.as_ref().expect("a layer");
        assert_eq!((layer.width, layer.height), (200, 160));
        assert_eq!(layer.tiles[0], key, "the screen's tiles keep their numbers");
        for y in 0..view.height {
            for x in 0..view.width {
                let at = y * view.width + x;
                if view.inside(x, y) {
                    assert_eq!(layer.bg[at], tiles::pack(0, 3, 5));
                } else if x < view.inner_x {
                    assert_eq!(layer.color(at), Some(view.pixels[at]), "({x}, {y})");
                    let (_, _, ty) = tiles::unpack(layer.bg[at]);
                    let row = (y as i32 - view.inner_y as i32).rem_euclid(8) as u8;
                    assert_eq!(ty, 7 - row, "flipped");
                } else {
                    assert_eq!(layer.color(at), None, "a bar: no tile");
                }
            }
        }
    }
}
