// SPDX-License-Identifier: MIT
//! The tile textures' atlas, without a graphics API: which texture sits in which slot, which
//! slots a frame needs uploaded, and the quads to draw with their atlas coordinates. The SDL
//! window and the browser's WebGL draw from it alike (docs/PLAN.md, "Tiles as textures").

use crate::tiles::{self, Quad, Textures, SLOT};
use rc_hw::tiles::{TileFrame, TileKey};
use std::collections::HashMap;

/// The atlas: `SLOTS_A_ROW` × `SLOTS_A_ROW` slots of `SLOT` pixels.
pub const SLOTS_A_ROW: usize = 64;
pub const SIZE: usize = SLOTS_A_ROW * SLOT;
const SLOTS: u32 = (SLOTS_A_ROW * SLOTS_A_ROW) as u32;

/// A tile's texture: the tile, and the hash of its patch when smoothed in context (else 0).
type TextureId = (TileKey, u64);

/// A frame's drawing: the textures to upload first (slot, `SLOT` × `SLOT` RGBA), then the quads
/// (in the frame's pixels) and the slot each samples.
pub struct Prepared {
    pub uploads: Vec<(u32, tiles::Texture)>,
    pub quads: Vec<(Quad, u32)>,
}

pub struct Atlas {
    slots: HashMap<TextureId, u32>,
    slot_ids: Vec<Option<TextureId>>,
    slot_used: Vec<u64>,
    free_slots: Vec<u32>,
    frames: u64,
}

impl Default for Atlas {
    fn default() -> Atlas {
        Atlas {
            slots: HashMap::new(),
            slot_ids: vec![None; SLOTS as usize],
            slot_used: vec![0; SLOTS as usize],
            free_slots: (0..SLOTS).rev().collect(),
            frames: 0,
        }
    }
}

/// A slot's top left in the atlas, in pixels.
pub fn slot_origin(s: u32) -> (usize, usize) {
    (
        (s as usize % SLOTS_A_ROW) * SLOT,
        (s as usize / SLOTS_A_ROW) * SLOT,
    )
}

impl Atlas {
    /// Forgets every texture (the textures' source changed: mode or pack).
    pub fn clear(&mut self) {
        *self = Atlas::default();
    }

    /// A free slot. When there is none, the slots no quad of this frame or the one before drew
    /// are given up (their textures are made again if they come back), so a slot this frame
    /// uses stays.
    fn free_slot(&mut self) -> u32 {
        if self.free_slots.is_empty() {
            for s in 0..SLOTS {
                if self.slot_used[s as usize] + 1 < self.frames {
                    if let Some(id) = self.slot_ids[s as usize].take() {
                        self.slots.remove(&id);
                    }
                    self.free_slots.push(s);
                }
            }
        }
        // A frame needs far fewer slots than there are.
        self.free_slots.pop().expect("a free slot in the atlas")
    }

    /// The frame's quads, background then objects, and the textures they lack.
    pub fn prepare(&mut self, frame: &TileFrame, textures: &mut Textures) -> Prepared {
        // Smoothing: whole tiles with their surroundings in their layer, so no seams.
        let smooth = textures.mode() == tiles::Mode::Smooth;
        self.frames += 1;
        let mut wanted: Vec<(Quad, TextureId, Option<Vec<tiles::Px>>)> = Vec::new();
        for layer in [&frame.bg, &frame.obj] {
            let pixels = smooth.then(|| tiles::layer_pixels(frame, layer));
            for q in tiles::quads(layer, frame.width) {
                let key = frame.tiles[usize::from(q.tile)];
                let patch = pixels
                    .as_deref()
                    .and_then(|p| tiles::patch(&q, p, frame.width));
                let id = (key, patch.as_deref().map_or(0, tiles::patch_hash));
                wanted.push((q, id, patch));
            }
        }
        // The slots this frame keeps, then the textures it lacks, made together.
        let mut missing: Vec<(TileKey, Option<Vec<tiles::Px>>)> = Vec::new();
        let mut missing_ids = std::collections::HashSet::new();
        for (_, id, patch) in &mut wanted {
            match self.slots.get(id) {
                Some(&s) => self.slot_used[s as usize] = self.frames,
                None => {
                    if missing_ids.insert(*id) {
                        missing.push((id.0, patch.take()));
                    }
                }
            }
        }
        let mut uploads = Vec::new();
        if !missing.is_empty() {
            let made = textures.make_many(&missing);
            for ((key, patch), t) in missing.iter().zip(made) {
                let id = (*key, patch.as_deref().map_or(0, tiles::patch_hash));
                let s = self.free_slot();
                self.slots.insert(id, s);
                self.slot_ids[s as usize] = Some(id);
                self.slot_used[s as usize] = self.frames;
                uploads.push((s, t));
            }
        }
        let quads = wanted
            .iter()
            .map(|(q, id, _)| (*q, self.slots[id]))
            .collect();
        Prepared { uploads, quads }
    }
}

/// The corners of each quad drawn into `dst` (x, y, width, height) for a frame `fw` × `fh`
/// pixels: four (x, y, u, v) a quad, top left, top right, bottom right, bottom left, with u and
/// v in 0..1 of the atlas.
pub fn corners(
    quads: &[(Quad, u32)],
    dst: (f32, f32, f32, f32),
    fw: usize,
    fh: usize,
) -> Vec<[f32; 4]> {
    let sx = dst.2 / fw as f32;
    let sy = dst.3 / fh as f32;
    let texel = SLOT as f32 / 8.0 / SIZE as f32;
    let mut out = Vec::with_capacity(quads.len() * 4);
    for &(q, s) in quads {
        let (ox, oy) = slot_origin(s);
        let (ox, oy) = (ox as f32 / SIZE as f32, oy as f32 / SIZE as f32);
        let x0 = dst.0 + f32::from(q.x) * sx;
        let y0 = dst.1 + f32::from(q.y) * sy;
        // From the far edge's own place, not x0 + w: neighbours then share their edge to the bit,
        // and no row or column of pixels falls between them.
        let x1 = dst.0 + f32::from(q.x + q.w) * sx;
        let y1 = dst.1 + f32::from(q.y + q.h) * sy;
        let (u0, u1) = (ox + q.u0 * texel, ox + q.u1 * texel);
        let (v0, v1) = (oy + q.v0 * texel, oy + q.v1 * texel);
        out.extend([
            [x0, y0, u0, v0],
            [x1, y0, u1, v0],
            [x1, y1, u1, v1],
            [x0, y1, u0, v1],
        ]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbouring_quads_share_their_edges_to_the_bit() {
        // A picture drawn at an uneven size (a full screen at 125 %, say): the bottom of one row
        // of runs is the top of the next, exactly, else a line of pixels falls between them.
        let quad = |x, y| Quad { x, y, w: 1, h: 1, tile: 0, u0: 0.0, u1: 8.0, v0: 0.0, v1: 8.0 };
        let mut quads = Vec::new();
        for y in 0..144 {
            for x in 0..160 {
                quads.push((quad(x, y), 0));
            }
        }
        let c = corners(&quads, (0.3, 17.7, 1199.9, 1079.6), 160, 144);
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
