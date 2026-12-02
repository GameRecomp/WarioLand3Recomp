// SPDX-License-Identifier: MIT
//! A minimal PNG writer for screenshots (RGB, uncompressed deflate blocks): no dependency.

use crate::{Picture, SCREEN_H, SCREEN_W};

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// The picture as a PNG file.
pub fn encode(picture: &Picture) -> Vec<u8> {
    let mut raw = Vec::with_capacity(SCREEN_H * (1 + SCREEN_W * 3));
    for row in picture.chunks(SCREEN_W) {
        raw.push(0);
        for &p in row {
            raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    file(SCREEN_W as u32, SCREEN_H as u32, 2, &raw)
}

/// RGBA pixels as a PNG file.
pub fn encode_rgba(w: usize, h: usize, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (1 + w * 4));
    for row in pixels.chunks(w) {
        raw.push(0);
        for p in row {
            raw.extend_from_slice(p);
        }
    }
    file(w as u32, h as u32, 6, &raw)
}

/// A PNG of filtered rows `raw` (colour type 2 or 6, 8 bits).
fn file(w: u32, h: u32, color_type: u8, raw: &[u8]) -> Vec<u8> {
    // zlib: stored blocks of at most 65535 bytes, then Adler-32.
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc_of_iend() {
        assert_eq!(super::crc32(b"IEND"), 0xae42_6082);
    }
}
