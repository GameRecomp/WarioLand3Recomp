// SPDX-License-Identifier: MIT
//! The tile textures' atlas, without a graphics API: which texture sits in which slot, which
//! slots a frame needs uploaded, and the quads to draw with their atlas coordinates. The SDL
//! window and the browser's WebGL draw from it alike (docs/PLAN.md, "Tiles as textures").

use crate::tiles::{self, Quad, Textures};
use rc_hw::tiles::{TileFrame, TileKey};
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;

/// The atlas's maps by texture, with the tile layer's fast hash (SipHash cost the frame's quads
/// a lookup each several times over).
type Fast = BuildHasherDefault<rc_hw::tiles::KeyHasher>;

/// The largest atlas made (a side, in pixels): every graphics API the window and the page use
/// takes textures this large.
pub const MAX_SIZE: usize = 4096;

/// The time, where there is a clock (not in the browser's WebAssembly, whose `Instant` panics).
#[derive(Clone, Copy)]
struct Clock(#[cfg(not(target_family = "wasm"))] std::time::Instant);

impl Clock {
    fn now() -> Clock {
        Clock(
            #[cfg(not(target_family = "wasm"))]
            std::time::Instant::now(),
        )
    }

    /// Seconds since `now`, where measured.
    fn elapsed(&self) -> Option<f32> {
        #[cfg(not(target_family = "wasm"))]
        return Some(self.0.elapsed().as_secs_f32());
        #[cfg(target_family = "wasm")]
        None
    }
}

/// A tile's texture: the tile, and the hash of its patch when smoothed in context (else 0).
type TextureId = (TileKey, u64);

/// Where a quad's texture comes from: its tile (with its patch when smoothed), or a line of text.
enum Source {
    Tile(Option<Vec<tiles::Px>>),
    Text(crate::text::TileText),
}

/// A frame's drawing: the textures to upload first (slot, [`Atlas::slot`] a side, RGBA), then the
/// quads (in the frame's pixels) and the slot each samples.
pub struct Prepared {
    pub uploads: Vec<(u32, tiles::Texture)>,
    pub quads: Vec<(Quad, u32)>,
}

/// The time a frame may spend smoothing textures (`tiles = smooth`), in seconds: the textures
/// beyond it are drawn plain this frame (a tile left out would leave a hole: an object gone for
/// a moment, the background's quads covering it) and smoothed in the frames after, so a new
/// screen or a fade (every tile in new colours each step) does not hold up a frame. A frame
/// usually lacks a few textures, well within it.
pub const SMOOTH_TIME: f32 = 0.002;

/// Textures smoothed a frame at the least, and where the time is not measured (the browser's
/// WebAssembly: one thread, about 0.2 ms a texture at the page's largest factor).
const SMOOTH_MIN: usize = 8;
const SMOOTH_UNMEASURED: usize = 12;

/// Slots of `slot` pixels in a square of `size`: as many as a power of two from 1024 to
/// [`MAX_SIZE`] holds with up to 64 a row (4096 slots; a frame needs a few hundred, and what
/// stays in the atlas is not made again when it comes back).
pub struct Atlas {
    slot: usize,
    size: usize,
    slots: HashMap<TextureId, u32, Fast>,
    slot_ids: Vec<Option<TextureId>>,
    slot_used: Vec<u64>,
    free_slots: Vec<u32>,
    frames: u64,
    /// What smoothing a texture took lately (seconds, measured over the frames' batches).
    smooth_cost: f32,
    /// Textures in the atlas drawn plain for now, still to be smoothed.
    plain_for_now: HashSet<TextureId, Fast>,
    /// Every texture smoothed in its frame, whatever the time (tests: the same output each run).
    no_time_limit: bool,
}

impl Default for Atlas {
    fn default() -> Atlas {
        Atlas::new(32)
    }
}

impl Atlas {
    /// An empty atlas for textures `slot` pixels a side (at most `MAX_SIZE / 32`).
    pub fn new(slot: usize) -> Atlas {
        let slot = slot.clamp(8, MAX_SIZE / 32);
        let size = (slot * 64).next_power_of_two().clamp(1024, MAX_SIZE);
        let n = ((size / slot) * (size / slot)) as u32;
        Atlas {
            slot,
            size,
            slots: HashMap::default(),
            slot_ids: vec![None; n as usize],
            slot_used: vec![0; n as usize],
            free_slots: (0..n).rev().collect(),
            frames: 0,
            smooth_cost: 0.0,
            plain_for_now: HashSet::default(),
            no_time_limit: false,
        }
    }

    /// Every texture smoothed in the frame that needs it, however long it takes: the atlas's
    /// output then depends on the frames only (to compare builds).
    pub fn without_time_limit(&mut self) {
        self.no_time_limit = true;
    }

    /// A texture's side.
    pub fn slot(&self) -> usize {
        self.slot
    }

    /// The atlas's side.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Forgets every texture (the textures' source changed: mode or pack).
    pub fn clear(&mut self) {
        *self = self.anew(self.slot);
    }

    /// An empty atlas for `slot`, keeping how it smooths.
    fn anew(&self, slot: usize) -> Atlas {
        Atlas {
            no_time_limit: self.no_time_limit,
            ..Atlas::new(slot)
        }
    }

    /// Textures `slot` a side from now on: when that changes, the atlas starts over (and may
    /// change its size: the texture behind it is made again). Whether it changed.
    pub fn set_slot(&mut self, slot: usize) -> bool {
        if slot == self.slot {
            return false;
        }
        *self = self.anew(slot);
        true
    }

    /// A slot's top left in the atlas, in pixels.
    pub fn slot_origin(&self, s: u32) -> (usize, usize) {
        let row = self.size / self.slot;
        (
            (s as usize % row) * self.slot,
            (s as usize / row) * self.slot,
        )
    }

    /// A free slot. When there is none, the slots no quad of this frame or the one before drew
    /// are given up (their textures are made again if they come back); if that frees none, those
    /// of the frame before too. A slot this frame uses always stays.
    fn free_slot(&mut self) -> u32 {
        for keep in [1, 0] {
            if !self.free_slots.is_empty() {
                break;
            }
            for s in 0..self.slot_used.len() {
                if self.slot_used[s] + keep < self.frames {
                    if let Some(id) = self.slot_ids[s].take() {
                        self.slots.remove(&id);
                        self.plain_for_now.remove(&id);
                    }
                    self.free_slots.push(s as u32);
                }
            }
        }
        // A frame needs far fewer slots than there are.
        self.free_slots.pop().expect("a free slot in the atlas")
    }

    /// Textures to smooth this frame: what [`SMOOTH_TIME`] allows at the cost measured lately.
    fn smooth_budget(&self) -> usize {
        if self.no_time_limit {
            return usize::MAX;
        }
        if cfg!(target_family = "wasm") || self.smooth_cost <= 0.0 {
            return SMOOTH_UNMEASURED;
        }
        ((SMOOTH_TIME / self.smooth_cost) as usize).clamp(SMOOTH_MIN, 1024)
    }

    /// A batch of `n` textures smoothed since `start`: the cost a texture, averaged over the
    /// batches (a few textures alone say little: threads take many at once).
    fn measured(&mut self, start: Clock, n: usize) {
        if n < 4 {
            return;
        }
        if let Some(t) = start.elapsed() {
            let each = t / n as f32;
            self.smooth_cost = if self.smooth_cost <= 0.0 {
                each
            } else {
                self.smooth_cost * 0.75 + each * 0.25
            };
        }
    }

    /// A free slot for `id`'s texture, used this frame.
    fn take_slot(&mut self, id: TextureId) -> u32 {
        let s = self.free_slot();
        self.slots.insert(id, s);
        self.slot_ids[s as usize] = Some(id);
        self.slot_used[s as usize] = self.frames;
        s
    }

    /// The frame's quads, background then objects, and the textures they lack.
    /// The textures' size is the atlas's slot: when it changed (another factor), the atlas
    /// starts over first, and the caller's texture must be made again at [`Atlas::size`].
    pub fn prepare(&mut self, frame: &TileFrame, textures: &mut Textures) -> Prepared {
        self.set_slot(textures.slot());
        // Smoothing: whole tiles with their surroundings in their layer, so no seams.
        let smooth = textures.mode() == tiles::Mode::Smooth;
        self.frames += 1;
        // Proportional text drawn again from the outline font: its tiles by their place.
        let lines = textures.text_lines(frame);
        let tile_px = smooth.then(|| tiles::tile_pixels(frame));
        let mut wanted: Vec<(Quad, TextureId, Source)> = Vec::new();
        let mut patch = [[0u8; 4]; tiles::PATCH * tiles::PATCH];
        // Where the objects' quads begin in `wanted`.
        let mut objects_from = 0;
        for (n, layer) in [&frame.bg, &frame.obj].into_iter().enumerate() {
            if n == 1 {
                objects_from = wanted.len();
            }
            let pixels = tile_px.as_deref().map(|t| tiles::layer_pixels_of(t, layer));
            for q in tiles::quads(layer, frame.width) {
                let key = frame.tiles[usize::from(q.tile)];
                let text = (n == 0 && !lines.is_empty() && q.u0 < q.u1 && q.v0 < q.v1)
                    .then(|| {
                        let at = (
                            i32::from(q.x) - q.u0 as i32,
                            i32::from(q.y) - q.v0 as i32,
                            q.tile,
                        );
                        lines.get(&at)
                    })
                    .flatten();
                if let Some(t) = text {
                    wanted.push((q, (key, t.hash()), Source::Text(t.clone())));
                    continue;
                }
                // The patch's hash names the texture; the patch itself is kept only when the
                // texture is still to be made.
                let id = match (&pixels, &tile_px) {
                    (Some(p), Some(t))
                        if tiles::patch_into(
                            &q,
                            p,
                            frame.width,
                            &t[usize::from(q.tile)],
                            &mut patch,
                        ) =>
                    {
                        (key, tiles::patch_hash(&patch))
                    }
                    _ => (key, 0),
                };
                let source = if id.1 != 0
                    && (!self.slots.contains_key(&id) || self.plain_for_now.contains(&id))
                {
                    Source::Tile(Some(patch.to_vec()))
                } else {
                    Source::Tile(None)
                };
                wanted.push((q, id, source));
            }
        }
        // The slots this frame keeps, then the textures it lacks, made together: the objects'
        // first, as smoothing takes them in this order while the time lasts (a scrolling
        // background brings many new tiles a frame, Wario and the enemies few, the same again).
        let mut missing: Vec<(TileKey, Option<Vec<tiles::Px>>)> = Vec::new();
        let mut missing_ids = Vec::new();
        let mut missing_text: Vec<(TextureId, tiles::Texture)> = Vec::new();
        let mut seen: HashSet<TextureId, Fast> = HashSet::default();
        let len = wanted.len();
        for i in (objects_from..len).chain(0..objects_from) {
            let (_, id, source) = &mut wanted[i];
            let slot = self.slots.get(id).copied();
            if let Some(s) = slot {
                self.slot_used[s as usize] = self.frames;
            }
            // In the atlas plain for now: smoothed when the time allows.
            let again = slot.is_some() && self.plain_for_now.contains(id);
            match slot.filter(|_| !again) {
                Some(_) => {}
                None => {
                    if seen.insert(*id) {
                        match source {
                            Source::Tile(patch) => {
                                missing.push((id.0, patch.take()));
                                missing_ids.push(*id);
                            }
                            Source::Text(t) => missing_text.push((*id, textures.make_text(t))),
                        }
                    }
                }
            }
        }
        let mut uploads = Vec::new();
        let made = if missing.is_empty() {
            Vec::new()
        } else {
            let budget = self.smooth_budget();
            let start = Clock::now();
            let made = textures.make_some(&missing, budget);
            if smooth {
                self.measured(start, missing.len().min(budget));
            }
            made
        };
        for ((id, t), (key, _)) in missing_ids.into_iter().zip(made).zip(&missing) {
            let had = self.slots.get(&id).copied();
            match (t, had) {
                // Smoothed: into its slot (taking the plain one's place).
                (Some(t), Some(s)) => {
                    self.plain_for_now.remove(&id);
                    uploads.push((s, t));
                }
                (Some(t), None) => uploads.push((self.take_slot(id), t)),
                // Not smoothed this frame: plain until it is.
                (None, Some(_)) => {}
                (None, None) => {
                    let s = self.take_slot(id);
                    self.plain_for_now.insert(id);
                    uploads.push((s, textures.plain(key)));
                }
            }
        }
        for (id, t) in missing_text {
            uploads.push((self.take_slot(id), t));
        }
        let quads = wanted
            .iter()
            .filter_map(|(q, id, _)| Some((*q, *self.slots.get(id)?)))
            .collect();
        Prepared { uploads, quads }
    }
}

impl Atlas {
    /// The corners of each quad drawn into `dst` (x, y, width, height) for a frame `fw` × `fh`
    /// pixels: four (x, y, u, v) a quad, top left, top right, bottom right, bottom left, with u and
    /// v in 0..1 of the atlas.
    pub fn corners(
        &self,
        quads: &[(Quad, u32)],
        dst: (f32, f32, f32, f32),
        fw: usize,
        fh: usize,
    ) -> Vec<[f32; 4]> {
        self.corners_moved(quads, dst, fw, fh, None)
    }

    /// As [`Atlas::corners`], each object's quads moved by its offset in the frame's pixels
    /// (`moved`, by OAM index: an object between two places).
    pub fn corners_moved(
        &self,
        quads: &[(Quad, u32)],
        dst: (f32, f32, f32, f32),
        fw: usize,
        fh: usize,
        moved: Option<&[(f32, f32); 40]>,
    ) -> Vec<[f32; 4]> {
        let sx = dst.2 / fw as f32;
        let sy = dst.3 / fh as f32;
        let size = self.size as f32;
        let texel = self.slot as f32 / 8.0 / size;
        let mut out = Vec::with_capacity(quads.len() * 4);
        for &(q, s) in quads {
            let (ox, oy) = self.slot_origin(s);
            let (ox, oy) = (ox as f32 / size, oy as f32 / size);
            let (mx, my) = match (moved, q.slot) {
                (Some(m), s) if s > 0 => m[usize::from(s - 1)],
                _ => (0.0, 0.0),
            };
            let x0 = dst.0 + (f32::from(q.x) + mx) * sx;
            let y0 = dst.1 + (f32::from(q.y) + my) * sy;
            // From the far edge's own place, not x0 + w: neighbours then share their edge to the bit,
            // and no row or column of pixels falls between them.
            let x1 = dst.0 + (f32::from(q.x + q.w) + mx) * sx;
            let y1 = dst.1 + (f32::from(q.y + q.h) + my) * sy;
            // Half an atlas texel inside the quad's texels: sampling at its edges never reaches
            // the next slot's texture (a 1-pixel line of another tile, as rounding would).
            let inset = |a: f32, b: f32| {
                let e = 0.5 / size * (b - a).signum();
                (a + e, b - e)
            };
            let (u0, u1) = inset(ox + q.u0 * texel, ox + q.u1 * texel);
            let (v0, v1) = inset(oy + q.v0 * texel, oy + q.v1 * texel);
            out.extend([
                [x0, y0, u0, v0],
                [x1, y0, u1, v0],
                [x1, y1, u1, v1],
                [x0, y1, u0, v1],
            ]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_quad_moves_by_its_offset_and_nothing_else_does() {
        let quad = |slot| Quad {
            x: 10,
            y: 20,
            w: 8,
            h: 8,
            tile: 0,
            slot,
            u0: 0.0,
            u1: 8.0,
            v0: 0.0,
            v1: 8.0,
        };
        let mut moved = [(0.0, 0.0); 40];
        moved[3] = (0.5, -0.25);
        let a = Atlas::default();
        let dst = (0.0, 0.0, 640.0, 576.0);
        let c = a.corners_moved(&[(quad(0), 0), (quad(4), 0)], dst, 160, 144, Some(&moved));
        assert_eq!((c[0][0], c[0][1]), (40.0, 80.0), "the background stays");
        assert_eq!(
            (c[4][0], c[4][1]),
            (42.0, 79.0),
            "object 3 half a pixel right, a quarter up"
        );
    }

    #[test]
    fn tiles_beyond_the_smoothing_time_are_drawn_plain_not_left_out() {
        // 40 tiles never seen, more than a frame smooths: every quad drawn the first frame (the
        // rest plain), all smoothed in the frames after.
        let mut frame = TileFrame::new(8 * 40, 8);
        frame.clear();
        for t in 0..40u8 {
            let id = frame.id(TileKey {
                data: [t; 16],
                colors: [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, u32::from(t)],
                transparent: false,
            });
            for y in 0..8 {
                for x in 0..8 {
                    frame.bg[y * frame.width + usize::from(t) * 8 + x] =
                        rc_hw::tiles::pack(id, x as u8, y as u8);
                }
            }
        }
        let mut textures = Textures::new(tiles::Mode::Smooth, None, None);
        let mut atlas = Atlas::default();
        let first = atlas.prepare(&frame, &mut textures);
        assert_eq!(first.quads.len(), 40, "every tile drawn");
        assert_eq!(first.uploads.len(), 40, "every tile in the atlas");
        assert!(!atlas.plain_for_now.is_empty(), "some plain for now");
        for _ in 0..20 {
            let p = atlas.prepare(&frame, &mut textures);
            assert_eq!(p.quads.len(), 40);
        }
        assert!(atlas.plain_for_now.is_empty(), "all smoothed since");
    }

    #[test]
    fn objects_are_smoothed_before_the_background() {
        // 40 background tiles never seen and one object's: the object's smoothed in the first
        // frame, however many background tiles wait.
        let mut frame = TileFrame::new(8 * 40, 16);
        frame.clear();
        let key = |t: u8| TileKey {
            data: [t; 16],
            colors: [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, u32::from(t)],
            transparent: false,
        };
        for t in 0..40u8 {
            let id = frame.id(key(t));
            for y in 0..8 {
                for x in 0..8 {
                    frame.bg[y * frame.width + usize::from(t) * 8 + x] =
                        rc_hw::tiles::pack(id, x as u8, y as u8);
                }
            }
        }
        let object = frame.id(TileKey {
            transparent: true,
            ..key(200)
        });
        for y in 0..8 {
            for x in 0..8 {
                frame.obj[(8 + y) * frame.width + 100 + x] =
                    rc_hw::tiles::pack(object, x as u8, y as u8);
            }
        }
        let mut textures = Textures::new(tiles::Mode::Smooth, None, None);
        let mut atlas = Atlas::default();
        atlas.prepare(&frame, &mut textures);
        assert!(
            !atlas.plain_for_now.is_empty(),
            "background tiles plain for now"
        );
        assert!(
            atlas
                .plain_for_now
                .iter()
                .all(|id| id.0 != frame.tiles[usize::from(object)]),
            "the object smoothed"
        );
    }

    #[test]
    fn neighbouring_quads_share_their_edges_to_the_bit() {
        // A picture drawn at an uneven size (a full screen at 125 %, say): the bottom of one row
        // of runs is the top of the next, exactly, else a line of pixels falls between them.
        let quad = |x, y| Quad {
            x,
            y,
            w: 1,
            h: 1,
            tile: 0,
            slot: 0,
            u0: 0.0,
            u1: 8.0,
            v0: 0.0,
            v1: 8.0,
        };
        let mut quads = Vec::new();
        for y in 0..144 {
            for x in 0..160 {
                quads.push((quad(x, y), 0));
            }
        }
        let c = Atlas::default().corners(&quads, (0.3, 17.7, 1199.9, 1079.6), 160, 144);
        for (i, q) in c.chunks(4).enumerate() {
            let (x, y) = (i % 160, i / 160);
            if x + 1 < 160 {
                assert_eq!(q[1][0].to_bits(), c[(i + 1) * 4][0].to_bits(), "column {x}");
            }
            if y + 1 < 144 {
                assert_eq!(q[2][1].to_bits(), c[(i + 160) * 4][1].to_bits(), "row {y}");
            }
        }
    }
}
