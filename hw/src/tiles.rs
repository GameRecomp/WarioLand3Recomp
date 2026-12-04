// SPDX-License-Identifier: MIT
//! The tile layer (docs/PLAN.md, "Tiles as textures"): for every pixel of a picture, which tile it
//! came from, where in the tile, and with which colours; for the background (or window) and for
//! an object shown over it.
//!
//! A tile is identified by its contents and its colours ([`TileKey`]), not by where it sits in
//! VRAM, so a tile copied elsewhere or loaded again later is the same texture. The PPU fills a
//! [`TileFrame`] while it draws, when asked to (`Ppu::set_tile_layer`); otherwise it costs nothing.

use crate::{SCREEN_H, SCREEN_W};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// A tile as the screen shows it: its 16 bytes of 2-bit pixels and its four colours
/// (`0x00RRGGBB`, after colour correction); for objects colour 0 is transparent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub data: [u8; 16],
    pub colors: [u32; 4],
    pub transparent: bool,
}

impl TileKey {
    /// The tile's colour index at (x, y), 0..=3.
    pub fn index(&self, x: usize, y: usize) -> u8 {
        let lo = self.data[y * 2];
        let hi = self.data[y * 2 + 1];
        let bit = 7 - x;
        ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1)
    }

    /// The tile as 8 × 8 RGBA pixels (transparent: alpha 0).
    pub fn rgba(&self) -> [[u8; 4]; 64] {
        let mut out = [[0u8; 4]; 64];
        for y in 0..8 {
            for x in 0..8 {
                let i = self.index(x, y);
                let c = self.colors[usize::from(i)];
                let a = if self.transparent && i == 0 { 0 } else { 255 };
                out[y * 8 + x] = [(c >> 16) as u8, (c >> 8) as u8, c as u8, a];
            }
        }
        out
    }

    /// A short name for the tile's pixels alone (packs replace a tile whatever its colours):
    /// FNV-1a over the 16 bytes, in hex.
    pub fn shape_hash(&self) -> String {
        let h = self.data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        });
        format!("{h:016x}")
    }
}

/// No source (no object shows there).
pub const NONE: u32 = u32::MAX;

/// A pixel's source: tile number in the frame's list, and the texel (after flipping).
pub fn pack(tile: u16, tx: u8, ty: u8) -> u32 {
    u32::from(tile) | (u32::from(tx) << 16) | (u32::from(ty) << 20)
}

/// An object's pixel's source as [`pack`], with the object's OAM index (0..40) in the top byte
/// (plus one; [`unpack`] does not see it), so a host can move each object on its own.
pub fn pack_object(tile: u16, tx: u8, ty: u8, slot: usize) -> u32 {
    pack(tile, tx, ty) | ((slot as u32 + 1) << 24)
}

/// The OAM index [`pack_object`] put in, if any.
pub fn object_slot(v: u32) -> Option<usize> {
    if v == NONE {
        return None;
    }
    match v >> 24 {
        0 => None,
        s => Some(s as usize - 1),
    }
}

pub fn unpack(v: u32) -> (u16, u8, u8) {
    (v as u16, ((v >> 16) & 7) as u8, ((v >> 20) & 7) as u8)
}

/// A fast hash for the layer's tile lookups (Fx's: a rotate, an xor and a multiply a word; the
/// default SipHash cost the tile layer most of its time). The numbers the layer gives do not
/// depend on it: they count the tiles in the order first seen.
#[derive(Default, Clone, Copy)]
pub struct KeyHasher(u64);

impl KeyHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for &w in words {
            self.add(u64::from_le_bytes(w));
        }
        if !rest.is_empty() {
            let mut b = [0u8; 8];
            b[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(b));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

/// One picture's tile layer: the screen's (160 × 144), or a wider view's
/// ([`crate::wide::Wide::tiles`]).
#[derive(Debug, Clone)]
pub struct TileFrame {
    pub width: usize,
    pub height: usize,
    /// Per pixel: the background or window tile ([`pack`]).
    pub bg: Vec<u32>,
    /// Per pixel: the object tile shown over it, or [`NONE`].
    pub obj: Vec<u32>,
    /// The tiles the picture uses.
    pub tiles: Vec<TileKey>,
    index: HashMap<TileKey, u16, BuildHasherDefault<KeyHasher>>,
    /// False when the picture is not made of tiles (the screen was off).
    pub valid: bool,
}

impl Default for TileFrame {
    fn default() -> TileFrame {
        TileFrame::new(SCREEN_W, SCREEN_H)
    }
}

impl TileFrame {
    /// An empty layer of `width × height` pixels.
    pub fn new(width: usize, height: usize) -> TileFrame {
        TileFrame {
            width,
            height,
            bg: vec![0; width * height],
            obj: vec![NONE; width * height],
            tiles: Vec::new(),
            index: HashMap::default(),
            valid: false,
        }
    }

    /// Starts a new picture.
    pub fn clear(&mut self) {
        self.tiles.clear();
        self.index.clear();
        self.obj.fill(NONE);
        self.valid = true;
    }

    /// The tile's number in this picture's list.
    pub fn id(&mut self, key: TileKey) -> u16 {
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.tiles.len() as u16;
        self.tiles.push(key);
        self.index.insert(key, i);
        i
    }

    /// The colour the layer gives pixel `at`: the object's where one shows, else the
    /// background's (what the picture must show there); none where it has no tile.
    pub fn color(&self, at: usize) -> Option<u32> {
        let v = match (self.obj[at], self.bg[at]) {
            (NONE, NONE) => return None,
            (NONE, v) | (v, _) => v,
        };
        let (t, tx, ty) = unpack(v);
        let k = &self.tiles[usize::from(t)];
        Some(k.colors[usize::from(k.index(usize::from(tx), usize::from(ty)))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_object_pixel_keeps_its_slot_apart_from_its_source() {
        let v = pack_object(300, 5, 6, 39);
        assert_eq!(unpack(v), (300, 5, 6));
        assert_eq!(object_slot(v), Some(39));
        assert_eq!(object_slot(pack(300, 5, 6)), None);
        assert_eq!(object_slot(NONE), None);
    }
}
