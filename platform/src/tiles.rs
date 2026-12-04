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
//! enlarged by OmniScale ([`crate::omniscale`]) to the size it is shown at.

use rc_hw::tiles::{unpack, TileFrame, TileKey, NONE};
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
    /// An object's quad: its OAM index plus one (`rc_hw::tiles::object_slot`), else 0.
    pub slot: u8,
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
    /// The object's OAM index plus one, 0 for none: one object's run only.
    slot: u8,
}

struct Open {
    y0: u16,
    ty0: u8,
    ty_last: u8,
    /// +1, -1, or 0 while it is one line tall.
    dy: i8,
}

/// The quads of one layer (`bg` or `obj` of a [`TileFrame`]), `width` pixels a line.
pub fn quads(layer: &[u32], width: usize) -> Vec<Quad> {
    let height = layer.len() / width;
    let mut out = Vec::new();
    // The runs still open from the line before, and this line's, in the order of x (runs on a
    // line do not overlap, so one walk through both pairs them).
    let mut open: Vec<(RunKey, Open)> = Vec::new();
    let mut next: Vec<(RunKey, Open)> = Vec::new();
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
            slot: k.slot,
            u0,
            u1,
            v0,
            v1,
        });
    };
    for y in 0..height {
        let row = &layer[y * width..(y + 1) * width];
        next.clear();
        let mut before = open.drain(..).peekable();
        let mut x = 0;
        while x < width {
            if row[x] == NONE {
                x += 1;
                continue;
            }
            let (tile, tx0, ty) = unpack(row[x]);
            let slot = (row[x] >> 24) as u8;
            let mut end = x + 1;
            let mut dx: i8 = 1;
            if end < width && row[end] != NONE {
                let (t2, tx2, ty2) = unpack(row[end]);
                if t2 == tile
                    && ty2 == ty
                    && (row[end] >> 24) as u8 == slot
                    && (tx2 as i8 - tx0 as i8).abs() == 1
                {
                    dx = tx2 as i8 - tx0 as i8;
                }
            }
            // The run goes on while each pixel is the one before with the next texel column: as
            // raw values, the column (bits 16-18) one up or down. Past 7 or below 0 the column
            // reaches bit 19, which no pixel has set (nor a texel outside 0..8): the run ends
            // there, as it must.
            let step = if dx > 0 {
                1u32 << 16
            } else {
                (1u32 << 16).wrapping_neg()
            };
            let mut want = row[x];
            while end < width {
                want = want.wrapping_add(step);
                if row[end] != want {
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
                slot,
            };
            // Extend the quad above when this run continues it a texel row further on.
            // Runs above that end before this one starts continue nowhere.
            while let Some((k, _)) = before.peek() {
                if k.x0 >= key.x0 {
                    break;
                }
                let (k, o) = before.next().expect("peeked");
                close(k, o, y as u16, &mut out);
            }
            let above = match before.peek() {
                Some((k, _)) if *k == key => before.next().map(|(_, o)| o),
                _ => None,
            };
            let entry = match above {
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
            next.push((key, entry));
            x = end;
        }
        for (k, o) in before {
            close(k, o, y as u16, &mut out);
        }
        std::mem::swap(&mut open, &mut next);
    }
    for (k, o) in open.drain(..) {
        close(k, o, height as u16, &mut out);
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
    let mut out = vec![0u32; frame.width * frame.height];
    let textures: Vec<Texture> = frame.tiles.iter().map(texture).collect();
    for layer in [&frame.bg, &frame.obj] {
        for q in quads(layer, frame.width) {
            let t = &textures[usize::from(q.tile)];
            for py in 0..q.h {
                for px in 0..q.w {
                    let fx = (f32::from(px) + 0.5) / f32::from(q.w);
                    let fy = (f32::from(py) + 0.5) / f32::from(q.h);
                    let p = t.sample(q.u0 + (q.u1 - q.u0) * fx, q.v0 + (q.v1 - q.v0) * fy);
                    if p[3] >= 128 {
                        let at = usize::from(q.y + py) * frame.width + usize::from(q.x + px);
                        out[at] =
                            (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
                    }
                }
            }
        }
    }
    out
}

/// An RGBA pixel.
pub type Px = [u8; 4];

/// How far the scaler looks past a tile (texels): OmniScale reads up to two texels from the one
/// a pixel lies in.
pub const CONTEXT: usize = 2;

/// A tile with the texels around it, `CONTEXT` on each side, in the tile's own orientation:
/// what the scaler reads to enlarge the tile as part of the picture.
pub const PATCH: usize = 8 + 2 * CONTEXT;

/// The pixels a layer shows: per pixel its tile's colour, transparent where the layer has none
/// (objects) or the tile's colour 0 is transparent.
pub fn layer_pixels(frame: &TileFrame, layer: &[u32]) -> Vec<Px> {
    layer_pixels_of(&tile_pixels(frame), layer)
}

/// Every tile's texels of the frame ([`TileKey::rgba`]), by the tile's number in the frame.
pub fn tile_pixels(frame: &TileFrame) -> Vec<[Px; 64]> {
    frame.tiles.iter().map(TileKey::rgba).collect()
}

/// [`layer_pixels`] with the tiles' texels already at hand ([`tile_pixels`]).
pub fn layer_pixels_of(tiles: &[[Px; 64]], layer: &[u32]) -> Vec<Px> {
    layer
        .iter()
        .map(|&v| {
            if v == NONE {
                return [0; 4];
            }
            let (t, tx, ty) = unpack(v);
            tiles[usize::from(t)][usize::from(ty) * 8 + usize::from(tx)]
        })
        .collect()
}

/// A tile with its surroundings ([`patch`]).
pub type Patch = [Px; PATCH * PATCH];

/// The quad's whole tile with its surroundings from `pixels` (a layer's, [`layer_pixels`]): also
/// for a quad that shows only part of the tile (an object's transparent pixels, a raster effect
/// split it), so every part of one tile gets the same texture and no seam runs through it.
/// Beyond the picture's edges the tile's own texels stand in (`tile`, [`TileKey::rgba`]), its
/// outermost ones repeated past it: so a tile at the edge has the same patch wherever the view's
/// edge cuts it (no new texture for each pixel the view scrolls). `width`: the layer's pixels a
/// line.
pub fn patch(q: &Quad, pixels: &[Px], width: usize, tile: &[Px; 64]) -> Option<Vec<Px>> {
    let mut out = [[0u8; 4]; PATCH * PATCH];
    patch_into(q, pixels, width, tile, &mut out).then(|| out.to_vec())
}

/// [`patch`] into `out`; whether the quad has one (one texel a pixel).
pub fn patch_into(q: &Quad, pixels: &[Px], width: usize, tile: &[Px; 64], out: &mut Patch) -> bool {
    let height = pixels.len() / width;
    // One texel a pixel, as the layer's quads are.
    if (q.u1 - q.u0).abs() != f32::from(q.w) || (q.v1 - q.v0).abs() != f32::from(q.h) {
        return false;
    }
    let (flip_x, flip_y) = (q.u1 < q.u0, q.v1 < q.v0);
    // The picture pixel showing texel 0 (mirrored: the one showing texel 7, counting back).
    let (u0, v0) = (q.u0 as i32, q.v0 as i32);
    let c = CONTEXT as i32;
    // The picture pixels of the patch's first and last column.
    let x_first = i32::from(q.x) + if flip_x { u0 - 1 + c } else { -c - u0 };
    let x_last = x_first
        + if flip_x {
            1 - PATCH as i32
        } else {
            PATCH as i32 - 1
        };
    let columns_inside = x_first.min(x_last) >= 0 && (x_first.max(x_last) as usize) < width;
    for py in 0..PATCH {
        // Texel (tx, ty) of the tile, -CONTEXT..8+CONTEXT, sits at this picture pixel.
        let ty = py as i32 - c;
        let y = i32::from(q.y) + if flip_y { v0 - 1 - ty } else { ty - v0 };
        let row = &mut out[py * PATCH..(py + 1) * PATCH];
        // A row wholly inside the picture: its pixels in one go (as below, pixel by pixel).
        if columns_inside && y >= 0 && (y as usize) < height {
            let line = y as usize * width;
            let from = x_first.min(x_last) as usize;
            let src = &pixels[line + from..line + from + PATCH];
            if flip_x {
                for (o, p) in row.iter_mut().zip(src.iter().rev()) {
                    *o = *p;
                }
            } else {
                row.copy_from_slice(src);
            }
            continue;
        }
        for (px, o) in row.iter_mut().enumerate() {
            let tx = px as i32 - c;
            let x = i32::from(q.x) + if flip_x { u0 - 1 - tx } else { tx - u0 };
            *o = if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                pixels[y as usize * width + x as usize]
            } else {
                tile[ty.clamp(0, 7) as usize * 8 + tx.clamp(0, 7) as usize]
            };
        }
    }
    true
}

/// A short name for a patch (the tile is part of it), for caching its texture: two pixels a
/// step, multiplied and rotated in (as FxHash), then mixed once more at the end.
pub fn patch_hash(patch: &[Px]) -> u64 {
    let word = |p: &Px| u64::from(u32::from_le_bytes(*p));
    let mut h = 0u64;
    for pair in patch.chunks(2) {
        let w = word(&pair[0]) | pair.get(1).map_or(0, |p| word(p) << 32);
        h = (h.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    // A final mix (from splitmix64), so every input bit reaches every output bit.
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// How tiles are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The plain picture (no tile layer).
    Off,
    /// The tiles as they are (with a pack, if any).
    Plain,
    /// The tiles enlarged by OmniScale to the size they are shown at (packs first).
    Smooth,
}

/// The factors textures are made at: 8 × the factor a side. The window and the page pick the one
/// the picture is shown at (on a 4K display about 15), so nothing is enlarged after.
pub const MIN_FACTOR: usize = 2;
pub const MAX_FACTOR: usize = 16;

/// A pack's files: a folder, or files in memory by name (the browser's, from its storage).
pub enum Pack {
    Dir(PathBuf),
    Files(HashMap<String, Vec<u8>>),
}

impl Pack {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        match self {
            Pack::Dir(d) => std::fs::read(d.join(name)).ok(),
            Pack::Files(f) => f.get(name).cloned(),
        }
    }

    /// The names of the pack's files.
    fn names(&self) -> std::collections::HashSet<String> {
        match self {
            Pack::Dir(d) => std::fs::read_dir(d)
                .map(|r| {
                    r.filter_map(|e| e.ok()?.file_name().into_string().ok())
                        .collect()
                })
                .unwrap_or_default(),
            Pack::Files(f) => f.keys().cloned().collect(),
        }
    }
}

/// Where tile textures come from: the pack, the outline font, the scaler.
pub struct Textures {
    mode: Mode,
    pack: Option<Pack>,
    /// The pack's files, read once: a tile it does not replace costs no look at the disk.
    pack_names: std::collections::HashSet<String>,
    glyphs: HashMap<String, char>,
    /// Proportional text's pieces (`lines.txt`).
    lines: crate::text::LineTable,
    /// The last frame's text (by the hash of its background), and none.
    found_lines: Option<(u64, HashMap<crate::text::Place, crate::text::TileText>)>,
    no_lines: HashMap<crate::text::Place, crate::text::TileText>,
    font: Option<ab_glyph::FontVec>,
    /// The game's messages and their translations, the language shown (`crate::captions`), the
    /// messages' finder, and the font translations are drawn from (the one built in).
    captions: Option<std::sync::Arc<crate::captions::Captions>>,
    language: Option<String>,
    matcher: crate::captions::Matcher,
    caption_font: Option<ab_glyph::FontVec>,
    dump: Option<PathBuf>,
    dumped: std::collections::HashSet<String>,
    factor: usize,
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
        Textures::with_pack(mode, pack.map(|p| Pack::Dir(p.to_path_buf())), dump)
    }

    /// As [`Textures::new`], the pack's files from anywhere.
    pub fn with_pack(mode: Mode, pack: Option<Pack>, dump: Option<&Path>) -> Textures {
        let mut glyphs = HashMap::new();
        let mut lines = crate::text::LineTable::default();
        let mut font = None;
        if let Some(p) = &pack {
            if let Some(text) = p.read("glyphs.txt").and_then(|b| String::from_utf8(b).ok()) {
                glyphs = parse_glyphs(&text);
            }
            if let Some(text) = p.read("lines.txt").and_then(|b| String::from_utf8(b).ok()) {
                lines = crate::text::LineTable::parse(&text);
            }
            if let Some(bytes) = p.read("font.ttf") {
                font = ab_glyph::FontVec::try_from_vec(bytes).ok();
            }
        }
        // A pack with a font but no table of its own: the game's font, as the table built in
        // knows it.
        if font.is_some() && glyphs.is_empty() {
            glyphs = parse_glyphs(GAME_GLYPHS);
        }
        if font.is_some() && lines.is_empty() {
            lines = crate::text::LineTable::parse(crate::text::GAME_LINES);
        }
        if let Some(d) = dump {
            let _ = std::fs::create_dir_all(d);
        }
        Textures {
            mode,
            pack_names: pack.as_ref().map(Pack::names).unwrap_or_default(),
            pack,
            glyphs,
            lines,
            found_lines: None,
            no_lines: HashMap::new(),
            font,
            captions: None,
            language: None,
            matcher: Default::default(),
            caption_font: None,
            dump: dump.map(Path::to_path_buf),
            dumped: Default::default(),
            factor: 4,
        }
    }

    /// The side of every texture made: 8 × the factor.
    pub fn slot(&self) -> usize {
        8 * self.factor
    }

    /// The factor textures are made at.
    pub fn factor(&self) -> usize {
        self.factor
    }

    /// Whether a pack is in use (its pictures are not smoothed textures: never cached as such).
    pub fn has_pack(&self) -> bool {
        self.pack.is_some()
    }

    /// The factor textures are made at (clamped to `MIN_FACTOR..=MAX_FACTOR`); whether it
    /// changed (then every texture made before has the old size).
    pub fn set_factor(&mut self, factor: usize) -> bool {
        let f = factor.clamp(MIN_FACTOR, MAX_FACTOR);
        let changed = f != self.factor;
        self.factor = f;
        changed
    }

    /// The factor for a picture shown `scale` times its size (a screen pixel's size in output
    /// pixels): the next whole one up, so textures are never enlarged after.
    pub fn factor_for(scale: f32) -> usize {
        (scale.ceil().max(1.0) as usize).clamp(MIN_FACTOR, MAX_FACTOR)
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The game's text from the outline font that comes with the program, unless the pack
    /// brought one of its own.
    pub fn use_outline_font(&mut self) {
        if self.font.is_none() {
            let _ = self.set_font(OUTLINE_FONT.to_vec());
        }
    }

    /// The game's text drawn from this outline font (TrueType or OpenType), whatever the pack
    /// says; the glyph table is the pack's if it has one, else the one built in for the game's
    /// font. Characters the font lacks keep the game's tile.
    pub fn set_font(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let font = ab_glyph::FontVec::try_from_vec(bytes).map_err(|e| format!("font: {e}"))?;
        self.font = Some(font);
        if self.glyphs.is_empty() {
            self.glyphs = parse_glyphs(GAME_GLYPHS);
        }
        if self.lines.is_empty() {
            self.lines = crate::text::LineTable::parse(crate::text::GAME_LINES);
        }
        Ok(())
    }

    /// The game's messages and their translations (`crate::captions`), drawn over the game's
    /// text in the language [`Textures::set_language`] chooses.
    pub fn set_captions(&mut self, captions: Option<std::sync::Arc<crate::captions::Captions>>) {
        self.captions = captions;
        self.found_lines = None;
    }

    /// The language translations are shown in (a code of the captions', e.g. `de`), none for
    /// the game's own text.
    pub fn set_language(&mut self, code: Option<&str>) {
        if self.language.as_deref() != code {
            self.language = code.map(str::to_string);
            self.found_lines = None;
        }
    }

    /// The frame's tiles that show text drawn again from the outline font: proportional text
    /// (none without a font), and the translation of the game's messages where one is shown.
    pub fn text_lines(
        &mut self,
        frame: &TileFrame,
    ) -> &HashMap<crate::text::Place, crate::text::TileText> {
        let lines = self.font.is_some() && !self.lines.is_empty();
        let translation = match (&self.captions, &self.language) {
            (Some(c), Some(l)) => c.translation(l).is_some(),
            _ => false,
        };
        if !lines && !translation {
            self.found_lines = None;
            return &self.no_lines;
        }
        // Looked for again only when the background changed (a still screen, a dialog: once).
        let h = crate::text::layer_hash(frame);
        if self.found_lines.as_ref().is_none_or(|(k, _)| *k != h) {
            let mut found = if lines {
                crate::text::find(frame, &self.lines)
            } else {
                HashMap::new()
            };
            if translation {
                found.extend(self.translated(frame));
            }
            self.found_lines = Some((h, found));
        }
        &self.found_lines.as_ref().expect("just found").1
    }

    /// The tiles of the frame's messages with their translation.
    fn translated(
        &mut self,
        frame: &TileFrame,
    ) -> HashMap<crate::text::Place, crate::text::TileText> {
        let (Some(captions), Some(language)) = (self.captions.clone(), self.language.clone())
        else {
            return HashMap::new();
        };
        let Some(translation) = captions.translation(&language) else {
            return HashMap::new();
        };
        if self.caption_font.is_none() {
            self.caption_font = ab_glyph::FontVec::try_from_vec(OUTLINE_FONT.to_vec()).ok();
        }
        let Some(font) = &self.caption_font else {
            return HashMap::new();
        };
        let found = self.matcher.find(frame, &captions.messages);
        crate::captions::draw(
            frame,
            &found,
            &captions.messages,
            translation,
            &Measured(font),
        )
    }

    /// A tile of a line of proportional text: its background, the pieces drawn from the font.
    pub fn make_text(&self, text: &crate::text::TileText) -> Texture {
        let slot = self.slot();
        let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
        let bg = rgb(text.background);
        let mut pixels = vec![[bg[0], bg[1], bg[2], 255]; slot * slot];
        let font = if text.translated {
            self.caption_font.as_ref()
        } else {
            self.font.as_ref()
        };
        if let Some(font) = font {
            let f = slot as f32 / 8.0;
            for (s, b) in &text.pieces {
                draw_fitted(
                    font,
                    s,
                    [b[0] * f, b[1] * f, b[2] * f, b[3] * f],
                    rgb(text.ink),
                    &mut pixels,
                    slot,
                );
            }
        }
        Texture { size: slot, pixels }
    }

    /// The tile's texture, [`Textures::slot`] a side.
    pub fn make(&mut self, k: &TileKey) -> Texture {
        self.make_in(k, None)
    }

    /// The tile's texture as it sits in the picture: smoothed with the texels around it
    /// ([`patch`]), so smoothed edges run on across tile borders. A pack's picture or a glyph
    /// still comes first.
    pub fn make_in(&mut self, k: &TileKey, patch: Option<&[Px]>) -> Texture {
        match self.replaced(k) {
            Some(t) => t,
            None => own(self.mode, self.factor, k, patch),
        }
    }

    /// Several textures at once ([`Textures::make_in`] each), the smoothing spread over threads
    /// when there are many (a new screen).
    pub fn make_many(&mut self, items: &[(TileKey, Option<Vec<Px>>)]) -> Vec<Texture> {
        self.make_some(items, usize::MAX)
            .into_iter()
            .map(|t| t.expect("every texture made"))
            .collect()
    }

    /// The tile's texture unsmoothed (nearest neighbour, the slot's size): drawn until the
    /// smoothed one is made.
    pub fn plain(&self, k: &TileKey) -> Texture {
        own(Mode::Plain, self.factor, k, None)
    }

    /// As [`Textures::make_many`], but at most `budget` of them smoothed, in their order; the
    /// rest are not made (none), to be asked for again. A pack's pictures and the font's glyphs
    /// cost little and are always made.
    pub fn make_some(
        &mut self,
        items: &[(TileKey, Option<Vec<Px>>)],
        budget: usize,
    ) -> Vec<Option<Texture>> {
        let mut out: Vec<Option<Texture>> = items.iter().map(|(k, _)| self.replaced(k)).collect();
        let todo: Vec<usize> = (0..items.len()).filter(|&i| out[i].is_none()).collect();
        let (mode, factor) = (self.mode, self.factor);
        let smooth = mode == Mode::Smooth;
        let now = &todo[..if smooth {
            budget.min(todo.len())
        } else {
            todo.len()
        }];
        let make = |i: usize| (i, own(mode, factor, &items[i].0, items[i].1.as_deref()));
        let threads = if smooth && now.len() >= 16 {
            threads()
        } else {
            1
        };
        let made: Vec<(usize, Texture)> = if threads > 1 {
            std::thread::scope(|s| {
                let handles: Vec<_> = now
                    .chunks(now.len().div_ceil(threads))
                    .map(|chunk| {
                        s.spawn(move || chunk.iter().map(|&i| make(i)).collect::<Vec<_>>())
                    })
                    .collect();
                handles
                    .into_iter()
                    .flat_map(|h| h.join().expect("smoothing thread"))
                    .collect()
            })
        } else {
            now.iter().map(|&i| make(i)).collect()
        };
        for (i, t) in made {
            out[i] = Some(t);
        }
        out
    }

    /// The pack's picture or the font's glyph for the tile, if there is one (and the tile
    /// dumped, the first time).
    fn replaced(&mut self, k: &TileKey) -> Option<Texture> {
        if self.dump.is_none() && self.pack.is_none() && self.font.is_none() {
            return None;
        }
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
                if !self.pack_names.contains(&name) {
                    continue;
                }
                if let Some(t) = p.read(&name).and_then(|b| load_png(&b, &name, self.slot())) {
                    return Some(t);
                }
            }
        }
        if let (Some(&ch), Some(font)) = (self.glyphs.get(&shape), &self.font) {
            use ab_glyph::Font;
            // A character the font lacks (kana in a Latin font): the game's own tile.
            if ch == ' ' || font.glyph_id(ch).0 != 0 {
                return Some(glyph(font, ch, k, self.slot()));
            }
        }
        None
    }
}

/// The glyph table for Wario Land 3's own text font (which tile shape is which character: English
/// letters, digits, signs, kana), for an outline font without a table of its own.
const GAME_GLYPHS: &str = include_str!("../../assets/packs/outline-font/glyphs.txt");

/// The outline font that comes with the program: M PLUS Rounded 1c Bold (SIL Open Font License,
/// LICENSES/MPLUSRounded1c.txt), cut down to the characters of the game's text.
const OUTLINE_FONT: &[u8] = include_bytes!("../../assets/fonts/MPLUSRounded1c-Bold.ttf");

/// A glyph table: `<shape> = <character>` lines (`space` for a blank, `#` comments).
fn parse_glyphs(text: &str) -> HashMap<String, char> {
    let mut glyphs = HashMap::new();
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
    glyphs
}

/// How many threads smoothing may use.
fn threads() -> usize {
    if cfg!(target_family = "wasm") {
        return 1;
    }
    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
}

/// A tile smoothed by OmniScale, `8 × factor` a side (with its surroundings when `patch` is
/// given): what [`Textures::make_some`] makes of a tile no pack replaces, on any thread.
pub fn smoothed(factor: usize, k: &TileKey, patch: Option<&[Px]>) -> Texture {
    own(Mode::Smooth, factor, k, patch)
}

/// The tile's own texture, `8 × factor` a side: as it is, or smoothed by OmniScale (with its
/// surroundings when `patch` is given, so it is exactly that part of the whole picture smoothed).
fn own(mode: Mode, factor: usize, k: &TileKey, patch: Option<&[Px]>) -> Texture {
    let size = 8 * factor;
    match (mode, patch) {
        (Mode::Smooth, Some(p)) => Texture {
            size,
            pixels: crate::omniscale::scale_part(p, PATCH, PATCH, factor, (CONTEXT, CONTEXT, 8, 8)),
        },
        (Mode::Smooth, None) => Texture {
            size,
            pixels: crate::omniscale::scale(&k.rgba(), 8, 8, factor),
        },
        _ => nearest(
            &Texture {
                size: 8,
                pixels: k.rgba().to_vec(),
            },
            size,
        ),
    }
}

/// A texture resized to `size` by nearest neighbour.
fn nearest(t: &Texture, size: usize) -> Texture {
    if t.size == size {
        return t.clone();
    }
    let mut pixels = vec![[0u8; 4]; size * size];
    // Each source row's line once, then copied to the lines below that show it too.
    let mut done = usize::MAX;
    for y in 0..size {
        let sy = y * t.size / size;
        if sy == done {
            pixels.copy_within((y - 1) * size..y * size, y * size);
            continue;
        }
        let src = &t.pixels[sy * t.size..(sy + 1) * t.size];
        for (x, p) in pixels[y * size..(y + 1) * size].iter_mut().enumerate() {
            *p = src[x * t.size / size];
        }
        done = sy;
    }
    Texture { size, pixels }
}

/// A pack's picture: square, a multiple of 8 a side, as RGBA, `slot` a side.
fn load_png(bytes: &[u8], name: &str, slot: usize) -> Option<Texture> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    if w != h || w % 8 != 0 || w == 0 {
        eprintln!("{name}: packs need square pictures, a multiple of 8 a side");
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
    Some(nearest(&Texture { size: w, pixels }, slot))
}

/// A character of the outline font in the tile's colours: its background colour 0 (or
/// transparent, for objects), the ink the colour the tile uses most.
fn glyph(font: &ab_glyph::FontVec, ch: char, k: &TileKey, slot: usize) -> Texture {
    let mut counts = [0usize; 4];
    for y in 0..8 {
        for x in 0..8 {
            counts[usize::from(k.index(x, y))] += 1;
        }
    }
    // The background: the colour the tile uses most (a letter covers less than half its cell),
    // colour 0 on objects (transparent there). The ink: the one used most besides it; a tile
    // without any takes the palette's colour farthest from the background.
    let distance = |a: u32, b: u32| {
        (0..3)
            .map(|s| ((a >> (8 * s)) as u8).abs_diff((b >> (8 * s)) as u8) as u32)
            .sum::<u32>()
    };
    let bg_index = if k.transparent {
        0
    } else {
        (0..4).max_by_key(|&i| (counts[i], 4 - i)).unwrap_or(0)
    };
    let others = (0..4).filter(|&i| i != bg_index);
    let ink_index = if others.clone().any(|i| counts[i] > 0) {
        others.max_by_key(|&i| counts[i]).unwrap_or(3)
    } else {
        others
            .max_by_key(|&i| distance(k.colors[i], k.colors[bg_index]))
            .unwrap_or(3)
    };
    let rgb = |c: u32| [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    let bg = rgb(k.colors[bg_index]);
    let ink = rgb(k.colors[ink_index]);
    let bg_alpha = if k.transparent { 0u8 } else { 255 };
    let mut pixels = vec![[bg[0], bg[1], bg[2], bg_alpha]; slot * slot];
    // The game's letter's place in its cell (its ink, every colour but the background): the
    // glyph fills it as the letter did, so the text keeps the game's size and spacing (a
    // font's own small letters, set by its em, look far apart in the game's 8-pixel cells).
    let ink_at = |x: usize, y: usize| usize::from(k.index(x, y)) != bg_index;
    let (mut x0, mut y0, mut x1, mut y1) = (8usize, 8usize, 0usize, 0usize);
    for y in 0..8 {
        for x in 0..8 {
            if ink_at(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x0 >= x1 || ch == ' ' {
        return Texture { size: slot, pixels };
    }
    let f = slot as f32 / 8.0;
    let target = [x0 as f32 * f, y0 as f32 * f, x1 as f32 * f, y1 as f32 * f];
    draw_fitted(font, &ch.to_string(), target, ink, &mut pixels, slot);
    Texture { size: slot, pixels }
}

/// The outline font measured for translations (`crate::captions`).
struct Measured<'a>(&'a ab_glyph::FontVec);

impl crate::captions::Measure for Measured<'_> {
    fn scale_for_cap(&self, cap: f32) -> f32 {
        use ab_glyph::{Font, ScaleFont};
        const REFERENCE: f32 = 1000.0;
        let font = self.0;
        let scaled = font.as_scaled(ab_glyph::PxScale::from(REFERENCE));
        let h = font
            .outline(font.glyph_id('H'))
            .map(|o| (o.bounds.max.y - o.bounds.min.y) * scaled.v_scale_factor())
            .filter(|&h| h > 0.0)
            .unwrap_or(REFERENCE * 0.7);
        cap * REFERENCE / h
    }

    fn glyph(&self, ch: char, scale: (f32, f32)) -> (f32, Option<[f32; 4]>) {
        use ab_glyph::{Font, ScaleFont};
        let font = self.0;
        let scaled = font.as_scaled(ab_glyph::PxScale {
            x: scale.0,
            y: scale.1,
        });
        let id = font.glyph_id(ch);
        let (hs, vs) = (scaled.h_scale_factor(), scaled.v_scale_factor());
        let ink = font.outline(id).map(|o| {
            // (ab_glyph's unscaled bounds: y growing upward.)
            let (a, b) = (-o.bounds.min.y * vs, -o.bounds.max.y * vs);
            [o.bounds.min.x * hs, a.min(b), o.bounds.max.x * hs, a.max(b)]
        });
        (scaled.h_advance(id), ink)
    }
}

/// How far a glyph may be stretched beyond its proportions to fill the game's letter's place:
/// the map's font has narrow letters (a W of 5 × 10 pixels), and a W kept in proportion there
/// is a small one.
const STRETCH: f32 = 2.0;

/// `text` set from `font` in one line: each glyph and its pen's place, and the ink's exact bounds
/// (x0, y0, x1, y1) from the pen's start on the baseline.
fn layout(
    font: &ab_glyph::FontVec,
    text: &str,
    scale: ab_glyph::PxScale,
) -> (Vec<(ab_glyph::GlyphId, f32)>, Option<[f32; 4]>) {
    use ab_glyph::{Font, ScaleFont};
    let scaled = font.as_scaled(scale);
    let (hs, vs) = (scaled.h_scale_factor(), scaled.v_scale_factor());
    let mut pen = 0.0;
    let mut glyphs = Vec::new();
    let mut bounds: Option<[f32; 4]> = None;
    for ch in text.chars() {
        let id = font.glyph_id(ch);
        if let Some(o) = font.outline(id) {
            // (ab_glyph's unscaled bounds: min.y the top, y growing upward.)
            let b = [
                pen + o.bounds.min.x * hs,
                -o.bounds.min.y * vs,
                pen + o.bounds.max.x * hs,
                -o.bounds.max.y * vs,
            ];
            let (y0, y1) = (b[1].min(b[3]), b[1].max(b[3]));
            bounds = Some(match bounds {
                None => [b[0], y0, b[2], y1],
                Some(u) => [u[0].min(b[0]), u[1].min(y0), u[2].max(b[2]), u[3].max(y1)],
            });
        }
        glyphs.push((id, pen));
        pen += scaled.h_advance(id);
    }
    (glyphs, bounds)
}

/// Draws `text` from `font` in `ink` fitted into `target` (x0, y0, x1, y1 in the texture's pixels,
/// which may reach beyond it): the ink fills the box, stretched either way by at most
/// [`STRETCH`] beyond the fit that keeps its proportions (a dash, a dot keep theirs). Exact bounds, so a
/// piece drawn into two neighbouring tiles meets itself to the pixel.
fn draw_fitted(
    font: &ab_glyph::FontVec,
    text: &str,
    target: [f32; 4],
    ink: [u8; 3],
    pixels: &mut [[u8; 4]],
    slot: usize,
) {
    use ab_glyph::Font;
    const REFERENCE: f32 = 1000.0;
    let (_, Some(r)) = layout(font, text, ab_glyph::PxScale::from(REFERENCE)) else {
        return;
    };
    let (tw, th) = (target[2] - target[0], target[3] - target[1]);
    let rw = (r[2] - r[0]).max(1.0) / REFERENCE;
    let rh = (r[3] - r[1]).max(1.0) / REFERENCE;
    let (fx, fy) = (tw / rw, th / rh);
    let even = fx.min(fy);
    let scale = ab_glyph::PxScale {
        x: fx.min(even * STRETCH),
        y: fy.min(even * STRETCH),
    };
    let (glyphs, Some(b)) = layout(font, text, scale) else {
        return;
    };
    let ox = (target[0] + target[2]) / 2.0 - (b[0] + b[2]) / 2.0;
    // A glyph lower than its box (a wide letter in a narrow one): on the box's floor, where the
    // line's letters stand, not floating in its middle.
    let oy = if scale.y < fy * 0.99 {
        target[3] - b[3]
    } else {
        (target[1] + target[3]) / 2.0 - (b[1] + b[3]) / 2.0
    };
    for (id, pen) in glyphs {
        let g = id.with_scale_and_position(scale, ab_glyph::point(ox + pen, oy));
        let Some(outlined) = font.outline_glyph(g) else {
            continue;
        };
        let pb = outlined.px_bounds();
        outlined.draw(|x, y, cov| {
            let px = x as i32 + pb.min.x as i32;
            let py = y as i32 + pb.min.y as i32;
            if px < 0 || py < 0 || px >= slot as i32 || py >= slot as i32 {
                return;
            }
            let p = &mut pixels[py as usize * slot + px as usize];
            let a = cov.clamp(0.0, 1.0);
            for i in 0..3 {
                p[i] = (f32::from(ink[i]) * a + f32::from(p[i]) * (1.0 - a)) as u8;
            }
            p[3] = p[3].max((a * 255.0) as u8);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_hw::tiles::pack;
    use rc_hw::{SCREEN_H, SCREEN_W};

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
    fn the_outline_font_has_every_character_of_the_game_text() {
        use ab_glyph::Font;
        let font = ab_glyph::FontVec::try_from_vec(OUTLINE_FONT.to_vec()).unwrap();
        let glyphs = parse_glyphs(GAME_GLYPHS);
        assert!(glyphs.len() > 200);
        // The glyph table's characters and those of the lines' pieces (the map's names).
        let lines = crate::text::GAME_LINES
            .lines()
            .filter_map(|l| l.split('#').next()?.split_once('=').map(|(_, c)| c.trim()))
            .flat_map(str::chars);
        let missing: String = glyphs
            .values()
            .copied()
            .chain(lines)
            .filter(|&c| c != ' ' && font.glyph_id(c).0 == 0)
            .collect();
        assert!(missing.is_empty(), "missing: {missing}");
        let mut t = Textures::new(Mode::Plain, None, None);
        t.use_outline_font();
        assert!(t.font.is_some() && !t.glyphs.is_empty());
    }

    #[test]
    fn the_outline_font_has_the_letters_of_translations() {
        // Translations (`crate::captions`) are drawn from it: Latin-1 and a few signs of
        // Western European languages.
        use ab_glyph::Font;
        let font = ab_glyph::FontVec::try_from_vec(OUTLINE_FONT.to_vec()).unwrap();
        let missing: String = (0x21u32..0x7f)
            .chain(0xa1..0x100)
            .filter_map(char::from_u32)
            .chain("œŒ‘’‚“”„…–—«»‹›€".chars())
            .filter(|&c| font.glyph_id(c).0 == 0)
            .collect();
        assert!(missing.is_empty(), "missing: {missing}");
    }

    #[test]
    fn composing_the_quads_at_one_texel_a_pixel_gives_the_picture() {
        let (f, picture) = frame_and_picture();
        assert_eq!(compose(&f, &plain), picture);
    }

    #[test]
    fn a_still_screen_is_few_quads() {
        let (f, _) = frame_and_picture();
        let n = quads(&f.bg, f.width).len();
        // 21 tile columns by 19 rows, plus the line with the scroll change.
        assert!(n < 21 * 19 + 40, "{n} quads");
    }

    #[test]
    fn tiles_smoothed_in_context_are_the_smoothed_picture() {
        // Every background quad, its whole tile smoothed with the surroundings (also where the
        // quad shows only part of it), is exactly that part of the whole picture smoothed at
        // once: no seams at tile borders or inside tiles, mirrored tiles too, at an even and an
        // odd factor; but next to the picture's edge. (At an odd factor a pixel in the very
        // middle of a texel belongs to its left or top quarter, as in the original; a mirrored
        // tile may differ there, inside its texels, never at a border.)
        let (f, _) = frame_and_picture();
        let pixels = layer_pixels(&f, &f.bg);
        for factor in [4, 5] {
            let whole = crate::omniscale::scale(&pixels, SCREEN_W, SCREEN_H, factor);
            let mut textures = Textures::new(Mode::Smooth, None, None);
            textures.set_factor(factor);
            let side = 8 * factor;
            let mut checked = 0;
            for q in quads(&f.bg, f.width) {
                let Some(p) = patch(&q, &pixels, SCREEN_W, &f.tiles[usize::from(q.tile)].rgba())
                else {
                    continue;
                };
                let t = textures.make_in(&f.tiles[usize::from(q.tile)], Some(&p));
                assert_eq!(t.size, side);
                // The pixels the quad covers (part of the tile on the line with the scroll
                // change), in the texture at its texels.
                let (u0, v0) = (q.u0 as usize * factor, q.v0 as usize * factor);
                for j in 0..usize::from(q.h) * factor {
                    for i in 0..usize::from(q.w) * factor {
                        let tx = if q.u1 < q.u0 { u0 - 1 - i } else { u0 + i };
                        let ty = if q.v1 < q.v0 { v0 - 1 - j } else { v0 + j };
                        let tie = |flip: bool, k: usize| {
                            factor % 2 == 1 && flip && k % factor == factor / 2
                        };
                        if tie(q.u1 < q.u0, tx) || tie(q.v1 < q.v0, ty) {
                            continue;
                        }
                        // Beyond the picture's edge a tile has its own texels (the whole
                        // picture repeats its edge): they differ next to that edge only.
                        let (px, py) =
                            (usize::from(q.x) + i / factor, usize::from(q.y) + j / factor);
                        if px < CONTEXT
                            || py < CONTEXT
                            || px + CONTEXT >= SCREEN_W
                            || py + CONTEXT >= SCREEN_H
                        {
                            continue;
                        }
                        let at = (factor * usize::from(q.y) + j) * factor * SCREEN_W
                            + factor * usize::from(q.x)
                            + i;
                        assert_eq!(t.pixels[ty * side + tx], whole[at], "quad {q:?} at {i},{j}");
                    }
                }
                checked += 1;
            }
            assert!(checked > 340, "{checked} quads");
        }
    }

    #[test]
    fn many_textures_at_once_are_the_same_as_one_by_one() {
        let (f, _) = frame_and_picture();
        let pixels = layer_pixels(&f, &f.bg);
        let items: Vec<(TileKey, Option<Vec<Px>>)> = quads(&f.bg, f.width)
            .iter()
            .map(|q| {
                let k = f.tiles[usize::from(q.tile)];
                (k, patch(q, &pixels, SCREEN_W, &k.rgba()))
            })
            .collect();
        let mut t = Textures::new(Mode::Smooth, None, None);
        let many = t.make_many(&items);
        for ((k, p), m) in items.iter().zip(&many) {
            assert_eq!(t.make_in(k, p.as_deref()).pixels, m.pixels);
        }
    }

    #[test]
    fn smoothing_leaves_flat_tiles_alone_and_makes_slots() {
        let flat = TileKey {
            data: [0xff, 0x00].repeat(8).try_into().unwrap(),
            colors: [0, 0x00aa_bbcc, 0, 0],
            transparent: false,
        };
        let mut smooth = Textures::new(Mode::Smooth, None, None);
        smooth.set_factor(15);
        let t = smooth.make(&flat);
        assert_eq!(t.size, 120);
        assert!(t.pixels.iter().all(|p| *p == [0xaa, 0xbb, 0xcc, 255]));
        let plain = Textures::new(Mode::Plain, None, None).make(&key(3, true));
        assert_eq!(plain.size, 32);
        assert_eq!(Textures::factor_for(14.9), 15);
        assert_eq!(Textures::factor_for(0.5), MIN_FACTOR);
        assert_eq!(Textures::factor_for(40.0), MAX_FACTOR);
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
    let t = glyph(&font, 'W', &k, 32);
    let ink = t.pixels.iter().filter(|p| p[0] < 128).count();
    assert!(ink > 50, "{ink} ink pixels");
}
