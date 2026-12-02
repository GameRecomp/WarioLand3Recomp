// SPDX-License-Identifier: MIT
//! Drawing a picture from its tiles (docs/PLAN.md, "Tiles as textures"), without SDL: the quads
//! ([`quads`]), the textures behind them ([`Textures`]), and a reference compositor on the CPU
//! ([`compose`]) that the tests hold to the plain picture.
//!
//! Quads: a run of pixels on a line from one row of one tile (texels counting up, or down where
//! the tile is flipped) is one quad; the same run on the following lines, a texel row further on
//! each, extends it. So a still screen is a few hundred quads, and a raster effect (a scroll
//! changed inside a line) simply ends one run and starts the next.
//!
//! Textures: per tile, by priority, a pack's picture for exactly these colours
//! (`<shape>_<colours>.png`), a pack's picture for the shape in any colours (`<shape>.png`), a
//! glyph of the pack's outline font for tiles its `glyphs.txt` names, or the tile itself, plain or
//! enlarged by the edge-directed scaler.

use rc_hw::tiles::{unpack, TileFrame, TileKey, NONE};
use rc_hw::{SCREEN_H, SCREEN_W};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A quad: pixels `x..x+w`, `y..y+h` of the picture show texels `u0..u1`, `v0..v1` of a tile
/// (in texels, 0..=8; `u1 < u0` where the tile is drawn mirrored).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub tile: u16,
    pub u0: f32,
    pub u1: f32,
    pub v0: f32,
    pub v1: f32,
}

/// A horizontal run on one line.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RunKey {
    x0: u16,
    x1: u16,
    tile: u16,
    /// The texel column at x0 and the direction (+1, -1).
    tx0: u8,
    dx: i8,
}

struct Open {
    y0: u16,
    ty0: u8,
    ty_last: u8,
    /// +1, -1, or 0 while it is one line tall.
    dy: i8,
}

/// The quads of one layer (`bg` or `obj` of a [`TileFrame`]).
pub fn quads(layer: &[u32; SCREEN_W * SCREEN_H]) -> Vec<Quad> {
    let mut out = Vec::new();
    let mut open: HashMap<RunKey, Open> = HashMap::new();
    let close = |k: RunKey, o: Open, y_end: u16, out: &mut Vec<Quad>| {
        let w = k.x1 - k.x0;
        let (u0, u1) = if k.dx >= 0 {
            (f32::from(k.tx0), f32::from(k.tx0) + f32::from(w))
        } else {
            (
                f32::from(k.tx0) + 1.0,
                f32::from(k.tx0) + 1.0 - f32::from(w),
            )
        };
        let h = y_end - o.y0;
        let (v0, v1) = if o.dy >= 0 {
            (f32::from(o.ty0), f32::from(o.ty0) + f32::from(h))
        } else {
            (
                f32::from(o.ty0) + 1.0,
                f32::from(o.ty0) + 1.0 - f32::from(h),
            )
        };
        out.push(Quad {
            x: k.x0,
            y: o.y0,
            w,
            h,
            tile: k.tile,
            u0,
            u1,
            v0,
            v1,
        });
    };
    for y in 0..SCREEN_H {
        let row = &layer[y * SCREEN_W..(y + 1) * SCREEN_W];
        let mut next: HashMap<RunKey, Open> = HashMap::new();
        let mut x = 0;
        while x < SCREEN_W {
            if row[x] == NONE {
                x += 1;
                continue;
            }
            let (tile, tx0, ty) = unpack(row[x]);
            let mut end = x + 1;
            let mut dx: i8 = 1;
            if end < SCREEN_W && row[end] != NONE {
                let (t2, tx2, ty2) = unpack(row[end]);
                if t2 == tile && ty2 == ty && (tx2 as i8 - tx0 as i8).abs() == 1 {
                    dx = tx2 as i8 - tx0 as i8;
                }
            }
            while end < SCREEN_W && row[end] != NONE {
                let (t2, tx2, ty2) = unpack(row[end]);
                let want = tx0 as i16 + dx as i16 * (end - x) as i16;
                if t2 != tile || ty2 != ty || i16::from(tx2) != want {
                    break;
                }
                end += 1;
            }
            let key = RunKey {
                x0: x as u16,
                x1: end as u16,
                tile,
                tx0,
                dx,
            };
            // Extend the quad above when this run continues it a texel row further on.
            let entry = match open.remove(&key) {
                Some(o) => {
                    let step = ty as i8 - o.ty_last as i8;
                    if (step == 1 || step == -1) && (o.dy == 0 || o.dy == step) {
                        Open {
                            ty_last: ty,
                            dy: step,
                            ..o
                        }
                    } else {
                        close(key, o, y as u16, &mut out);
                        Open {
                            y0: y as u16,
                            ty0: ty,
                            ty_last: ty,
                            dy: 0,
                        }
                    }
                }
                None => Open {
                    y0: y as u16,
                    ty0: ty,
                    ty_last: ty,
                    dy: 0,
                },
            };
            next.insert(key, entry);
            x = end;
        }
        for (k, o) in open.drain() {
            close(k, o, y as u16, &mut out);
        }
        open = next;
    }
    for (k, o) in open.drain() {
        close(k, o, SCREEN_H as u16, &mut out);
    }
    // A fixed order, so the same picture gives the same list.
    out.sort_by_key(|q| (q.y, q.x));
    out
}

/// RGBA pixels of a square texture, `size` a side.
#[derive(Debug, Clone)]
pub struct Texture {
    pub size: usize,
    pub pixels: Vec<[u8; 4]>,
}

impl Texture {
    fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        let s = self.size as f32 / 8.0;
        let x = ((u * s) as usize).min(self.size - 1);
        let y = ((v * s) as usize).min(self.size - 1);
        self.pixels[y * self.size + x]
    }
}

/// Draws the frame's quads with `texture` for each tile, one texel per pixel's centre: the
/// reference for the GPU path, and at 1× the plain picture again.
pub fn compose(frame: &TileFrame, texture: &dyn Fn(&TileKey) -> Texture) -> Vec<u32> {
    let mut out = vec![0u32; SCREEN_W * SCREEN_H];
    let textures: Vec<Texture> = frame.tiles.iter().map(texture).collect();
    for layer in [&frame.bg, &frame.obj] {
        for q in quads(layer) {
            let t = &textures[usize::from(q.tile)];
            for py in 0..q.h {
                for px in 0..q.w {
                    let fx = (f32::from(px) + 0.5) / f32::from(q.w);
                    let fy = (f32::from(py) + 0.5) / f32::from(q.h);
                    let p = t.sample(q.u0 + (q.u1 - q.u0) * fx, q.v0 + (q.v1 - q.v0) * fy);
                    if p[3] >= 128 {
                        let at = usize::from(q.y + py) * SCREEN_W + usize::from(q.x + px);
                        out[at] =
                            (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
                    }
                }
            }
        }
    }
    out
}

/// How tiles are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The plain picture (no tile layer).
    Off,
    /// The tiles as they are (with a pack, if any).
    Plain,
    /// The tiles enlarged four times by the edge-directed scaler (packs first).
    Smooth,
}

/// The texture side every tile gets in the atlas.
pub const SLOT: usize = 32;

/// Where tile textures come from: the pack, the outline font, the scaler.
pub struct Textures {
    mode: Mode,
    pack: Option<PathBuf>,
    glyphs: HashMap<String, char>,
    font: Option<ab_glyph::FontVec>,
    dump: Option<PathBuf>,
    dumped: std::collections::HashSet<String>,
}

fn colors_hash(k: &TileKey) -> String {
    let h = k
        .colors
        .iter()
        .fold(0xcbf2_9ce4u32, |h, &c| (h ^ c).wrapping_mul(0x0100_0193));
    format!("{h:08x}{}", if k.transparent { "t" } else { "" })
}

impl Textures {
    /// `pack`: a folder with `<shape>[_<colours>].png` pictures and, optionally, `font.ttf` with
    /// `glyphs.txt` (`<shape> = <character>` lines); `dump`: a folder to write every new tile to.
    pub fn new(mode: Mode, pack: Option<&Path>, dump: Option<&Path>) -> Textures {
        let mut glyphs = HashMap::new();
        let mut font = None;
        if let Some(p) = pack {
            if let Ok(text) = std::fs::read_to_string(p.join("glyphs.txt")) {
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or("");
                    if let Some((h, c)) = line.split_once('=') {
                        let c = c.trim();
                        let ch = if c == "space" {
                            Some(' ')
                        } else {
                            c.chars().next()
                        };
                        if let Some(ch) = ch {
                            glyphs.insert(h.trim().to_string(), ch);
                        }
                    }
                }
            }
            if let Ok(bytes) = std::fs::read(p.join("font.ttf")) {
                font = ab_glyph::FontVec::try_from_vec(bytes).ok();
            }
        }
        if let Some(d) = dump {
            let _ = std::fs::create_dir_all(d);
        }
        Textures {
            mode,
            pack: pack.map(Path::to_path_buf),
            glyphs,
            font,
            dump: dump.map(Path::to_path_buf),
            dumped: Default::default(),
        }
    }

    /// The tile's texture, `SLOT` a side.
    pub fn make(&mut self, k: &TileKey) -> Texture {
        let shape = k.shape_hash();
        let colors = colors_hash(k);
        if let Some(d) = &self.dump {
            let name = format!("{shape}_{colors}");
            if self.dumped.insert(name.clone()) {
                let px: Vec<[u8; 4]> = k.rgba().to_vec();
                let _ = std::fs::write(
                    d.join(format!("{name}.png")),
                    crate::png::encode_rgba(8, 8, &px),
                );
            }
        }
        if let Some(p) = &self.pack {
            for name in [format!("{shape}_{colors}.png"), format!("{shape}.png")] {
                if let Some(t) = load_png(&p.join(name)) {
                    return t;
                }
            }
        }
        if let (Some(&ch), Some(font)) = (self.glyphs.get(&shape), &self.font) {
            return glyph(font, ch, k);
        }
        let base = k.rgba().to_vec();
        let pixels = match self.mode {
            Mode::Smooth => {
                let big = crate::upscale::scale4x(&base, 8, 8);
                crate::upscale::sharpen(&big, 32, 32, 0.6)
            }
            _ => base,
        };
        let size = if self.mode == Mode::Smooth { 32 } else { 8 };
        nearest(&Texture { size, pixels }, SLOT)
    }
}

/// A texture resized to `size` by nearest neighbour (sizes are multiples of 8).
fn nearest(t: &Texture, size: usize) -> Texture {
    if t.size == size {
        return t.clone();
    }
    let mut pixels = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            pixels.push(t.pixels[(y * t.size / size) * t.size + x * t.size / size]);
        }
    }
    Texture { size, pixels }
}

/// A pack's picture: square, a multiple of 8 a side, as RGBA.
fn load_png(path: &Path) -> Option<Texture> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w != h || w % 8 != 0 || w == 0 {
        eprintln!(
            "{}: packs need square pictures, a multiple of 8 a side",
            path.display()
        );
        return None;
    }
    let ch = info.color_type.samples();
    let pixels = buf[..w * h * ch]
        .chunks(ch)
        .map(|p| match ch {
            4 => [p[0], p[1], p[2], p[3]],
            3 => [p[0], p[1], p[2], 255],
            2 => [p[0], p[0], p[0], p[1]],
            _ => [p[0], p[0], p[0], 255],
        })
        .collect();
    Some(nearest(&Texture { size: w, pixels }, SLOT))
}

/// A character of the outline font in the tile's colours: its background colour 0 (or
/// transparent, for objects), the ink the colour the tile uses most.
fn glyph(font: &ab_glyph::FontVec, ch: char, k: &TileKey) -> Texture {
    use ab_glyph::{Font, ScaleFont};
    let mut counts = [0usize; 4];
    for y in 0..8 {
        for x in 0..8 {
            counts[usize::from(k.index(x, y))] += 1;
        }
    }
    // The ink: the colour the tile's pixels use most besides colour 0; a tile without any takes
    // the palette's colour farthest from colour 0.
    let distance = |a: u32, b: u32| {
        (0..3)
            .map(|s| ((a >> (8 * s)) as u8).abs_diff((b >> (8 * s)) as u8) as u32)
            .sum::<u32>()
    };
    let ink_index = if counts[1..].iter().any(|&n| n > 0) {
        (1..4).max_by_key(|&i| counts[i]).unwrap_or(3)
    } else {
        (1..4)
            .max_by_key(|&i| distance(k.colors[i], k.colors[0]))
            .unwrap_or(3)
    };
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    let bg = rgb(k.colors[0]);
    let ink = rgb(k.colors[ink_index]);
    let bg_alpha = if k.transparent { 0u8 } else { 255 };
    let mut pixels = vec![[bg[0], bg[1], bg[2], bg_alpha]; SLOT * SLOT];
    let scaled = font.as_scaled(SLOT as f32);
    let g = scaled.scaled_glyph(ch);
    let advance = scaled.h_advance(g.id);
    let mut g = g;
    g.position = ab_glyph::point((SLOT as f32 - advance) / 2.0, scaled.ascent() * 0.9);
    if let Some(outlined) = font.outline_glyph(g) {
        let b = outlined.px_bounds();
        outlined.draw(|x, y, cov| {
            let px = x as i32 + b.min.x as i32;
            let py = y as i32 + b.min.y as i32;
            if px < 0 || py < 0 || px >= SLOT as i32 || py >= SLOT as i32 {
                return;
            }
            let p = &mut pixels[py as usize * SLOT + px as usize];
            let a = cov.clamp(0.0, 1.0);
            for i in 0..3 {
                p[i] = (f32::from(ink[i]) * a + f32::from(p[i]) * (1.0 - a)) as u8;
            }
            p[3] = p[3].max((a * 255.0) as u8);
        });
    }
    Texture { size: SLOT, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_hw::tiles::pack;

    fn key(seed: u8, transparent: bool) -> TileKey {
        let mut data = [0u8; 16];
        for (i, d) in data.iter_mut().enumerate() {
            *d = seed.wrapping_mul(37).wrapping_add(i as u8 * 11);
        }
        TileKey {
            data,
            colors: [0x112233, 0x445566 + u32::from(seed), 0x778899, 0xaabbcc],
            transparent,
        }
    }

    fn plain(k: &TileKey) -> Texture {
        Texture {
            size: 8,
            pixels: k.rgba().to_vec(),
        }
    }

    /// A picture built the way the PPU does it: tiles in a scrolled grid, some mirrored, a
    /// scroll change inside one line, objects over it.
    fn frame_and_picture() -> (TileFrame, Vec<u32>) {
        let mut f = TileFrame::default();
        f.clear();
        let keys: Vec<TileKey> = (0..6).map(|i| key(i, false)).collect();
        let ids: Vec<u16> = keys.iter().map(|k| f.id(*k)).collect();
        let obj = key(9, true);
        let obj_id = f.id(obj);
        let mut picture = vec![0u32; SCREEN_W * SCREEN_H];
        for y in 0..SCREEN_H {
            let scx = if y == 70 { 3 } else { 5 };
            for x in 0..SCREEN_W {
                let sx = if y == 70 && x >= 80 { x + 9 } else { x + scx };
                let t = (sx / 8 + y / 8 * 3) % 6;
                let flip_x = t % 2 == 1;
                let flip_y = t == 4;
                let mut tx = (sx % 8) as u8;
                let mut ty = (y % 8) as u8;
                if flip_x {
                    tx = 7 - tx;
                }
                if flip_y {
                    ty = 7 - ty;
                }
                let k = &keys[t];
                f.bg[y * SCREEN_W + x] = pack(ids[t], tx, ty);
                picture[y * SCREEN_W + x] = k.colors[usize::from(k.index(tx.into(), ty.into()))];
                // An object at (40..48, 50..58), its transparent pixels showing the background.
                if (40..48).contains(&x) && (50..58).contains(&y) {
                    let (ox, oy) = (x - 40, y - 50);
                    let i = obj.index(ox, oy);
                    if i != 0 {
                        f.obj[y * SCREEN_W + x] = pack(obj_id, ox as u8, oy as u8);
                        picture[y * SCREEN_W + x] = obj.colors[usize::from(i)];
                    }
                }
            }
        }
        (f, picture)
    }

    #[test]
    fn composing_the_quads_at_one_texel_a_pixel_gives_the_picture() {
        let (f, picture) = frame_and_picture();
        assert_eq!(compose(&f, &plain), picture);
    }

    #[test]
    fn a_still_screen_is_few_quads() {
        let (f, _) = frame_and_picture();
        let n = quads(&f.bg).len();
        // 21 tile columns by 19 rows, plus the line with the scroll change.
        assert!(n < 21 * 19 + 40, "{n} quads");
    }

    #[test]
    fn smoothing_leaves_flat_tiles_alone_and_makes_slots() {
        let flat = TileKey {
            data: [0xff, 0x00].repeat(8).try_into().unwrap(),
            colors: [0, 0x00aa_bbcc, 0, 0],
            transparent: false,
        };
        let t = Textures::new(Mode::Smooth, None, None).make(&flat);
        assert_eq!(t.size, SLOT);
        assert!(t.pixels.iter().all(|p| *p == [0xaa, 0xbb, 0xcc, 255]));
        let plain = Textures::new(Mode::Plain, None, None).make(&key(3, true));
        assert_eq!(plain.size, SLOT);
    }
}

/// With an outline font at `RC_TEST_FONT` (a TTF file; none is in the repository).
#[cfg(test)]
#[test]
#[ignore]
fn a_glyph_has_ink() {
    let Ok(path) = std::env::var("RC_TEST_FONT") else {
        return;
    };
    let font = ab_glyph::FontVec::try_from_vec(std::fs::read(path).unwrap()).unwrap();
    let k = TileKey {
        data: [0; 16],
        colors: [0x00ff_ffff, 0, 0x0080_8080, 0],
        transparent: false,
    };
    let t = glyph(&font, 'W', &k);
    let ink = t.pixels.iter().filter(|p| p[0] < 128).count();
    assert!(ink > 50, "{ink} ink pixels");
}
