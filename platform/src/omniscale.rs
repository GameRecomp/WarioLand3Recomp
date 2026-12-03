// SPDX-License-Identifier: MIT
//! OmniScale: pixel art enlarged by any whole factor (`tiles = smooth`, docs/PLAN.md "Tiles as
//! textures"). Ported to Rust from SameBoy's `Shaders/OmniScale.fsh`, which carries this notice:
//!
//! > Copyright (c) 2015-2026 Lior Halphon
//! >
//! > Permission is hereby granted, free of charge, to any person obtaining a copy of this
//! > software and associated documentation files (the "Software"), to deal in the Software
//! > without restriction, including without limitation the rights to use, copy, modify, merge,
//! > publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
//! > to whom the Software is furnished to do so, subject to the following conditions:
//! >
//! > The above copyright notice and this permission notice shall be included in all copies or
//! > substantial portions of the Software.
//! >
//! > THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
//! > INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR
//! > PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE
//! > FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
//! > OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
//! > DEALINGS IN THE SOFTWARE.
//!
//! The algorithm (HQnx's patterns, its output drawn as a resolution independent picture): every
//! output pixel looks at the texel it lies in and the eight around it, from the corner of the
//! texel it is nearest to; which of them differ from the texel (in the HQ colour space) makes a
//! pattern, and the pattern picks how the corner is drawn: the texel itself, a blend towards a
//! neighbour, or an edge through the corner at the angle the neighbours suggest, softened over
//! one output pixel. Where the nine are not enough, seven more decide a diagonal. Colours are
//! blended in linear light (gamma 2.2), as SameBoy does.
//!
//! What is ours: the pattern and the neighbours are worked out once per quarter of a texel, not
//! per output pixel (the same decisions, made fewer times); a texel's transparency counts as a
//! difference and colours are blended with premultiplied alpha, so outlines of objects get
//! smooth without fringes; sampling past the picture's edge repeats the edge, so a tile scaled
//! with two texels of its surroundings is exactly that part of the whole picture scaled. At an
//! odd factor a pixel in the very middle of a texel belongs to its left or top quarter, as in
//! the original, so a mirrored picture may differ from the picture mirrored in those pixels.

type Px = [u8; 4];

/// A colour in linear light, premultiplied by its alpha.
type Lin = [f32; 4];

/// sRGB-ish (gamma 2.2) byte to linear, and linear (in 4096 steps) back.
struct Gamma {
    decode: [f32; 256],
    encode: Vec<u8>,
}

const ENCODE_STEPS: usize = 4096;

fn gamma() -> &'static Gamma {
    static G: std::sync::OnceLock<Gamma> = std::sync::OnceLock::new();
    G.get_or_init(|| {
        let mut decode = [0f32; 256];
        for (i, d) in decode.iter_mut().enumerate() {
            *d = (i as f32 / 255.0).powf(2.2);
        }
        let encode = (0..=ENCODE_STEPS)
            .map(|i| ((i as f32 / ENCODE_STEPS as f32).powf(1.0 / 2.2) * 255.0).round() as u8)
            .collect();
        Gamma { decode, encode }
    })
}

/// A texel as the algorithm sees it: its colour, and its place in the HQ colour space.
#[derive(Clone, Copy)]
struct Texel {
    lin: Lin,
    hq: [f32; 3],
    opaque: bool,
    raw: Px,
}

fn texel(p: Px, g: &Gamma) -> Texel {
    let (r, gr, b) = (
        g.decode[usize::from(p[0])],
        g.decode[usize::from(p[1])],
        g.decode[usize::from(p[2])],
    );
    let a = f32::from(p[3]) / 255.0;
    Texel {
        lin: [r * a, gr * a, b * a, a],
        hq: [
            0.250 * r + 0.250 * gr + 0.250 * b,
            0.250 * r - 0.250 * b,
            -0.125 * r + 0.250 * gr - 0.125 * b,
        ],
        opaque: p[3] >= 128,
        raw: p,
    }
}

fn is_different(a: &Texel, b: &Texel) -> bool {
    if a.opaque != b.opaque {
        return true;
    }
    if !a.opaque {
        return false;
    }
    (a.hq[0] - b.hq[0]).abs() > 0.018
        || (a.hq[1] - b.hq[1]).abs() > 0.002
        || (a.hq[2] - b.hq[2]).abs() > 0.005
}

fn mix(a: Lin, b: Lin, t: f32) -> Lin {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

fn sum3(a: Lin, wa: f32, b: Lin, wb: f32, c: Lin, wc: f32) -> Lin {
    [
        a[0] * wa + b[0] * wb + c[0] * wc,
        a[1] * wa + b[1] * wb + c[1] * wc,
        a[2] * wa + b[2] * wb + c[2] * wc,
        a[3] * wa + b[3] * wb + c[3] * wc,
    ]
}

/// One quarter of a texel (the corner towards `-o`): its nine neighbours, from the corner's
/// side, and the decisions that do not depend on where in the quarter a pixel lies.
struct Quarter {
    w: [Lin; 9],
    pattern: u32,
    /// is_different(w1, w5), (w7, w3), (w3, w1); w0 against w1 or w3.
    d15: bool,
    d73: bool,
    d31: bool,
    d0: bool,
    /// The diagonal solved by sixteen samples is drawn (`diagonal_bias <= 0`).
    diagonal: bool,
    /// All nine the same texel: the quarter is that texel.
    flat: Option<Px>,
}

fn quarter(src: &[Texel], w: usize, h: usize, tx: i32, ty: i32, ox: i32, oy: i32) -> Quarter {
    let at = |dx: i32, dy: i32| -> &Texel {
        let x = (tx + dx).clamp(0, w as i32 - 1) as usize;
        let y = (ty + dy).clamp(0, h as i32 - 1) as usize;
        &src[y * w + x]
    };
    let n = [
        at(-ox, -oy),
        at(0, -oy),
        at(ox, -oy),
        at(-ox, 0),
        at(0, 0),
        at(ox, 0),
        at(-ox, oy),
        at(0, oy),
        at(ox, oy),
    ];
    let c = n[4];
    let flat = n.iter().all(|t| t.raw == c.raw).then_some(c.raw);
    let mut pattern = 0u32;
    for (bit, i) in [0, 1, 2, 3, 5, 6, 7, 8].into_iter().enumerate() {
        if is_different(n[i], c) {
            pattern |= 1 << bit;
        }
    }
    // The sixteen-sample diagonal, needed only in the last case; cheap enough to decide always.
    let mut wide = pattern;
    for (bit, (dx, dy)) in [
        (-2 * ox, -2 * oy),
        (-ox, -2 * oy),
        (0, -2 * oy),
        (ox, -2 * oy),
        (-2 * ox, -oy),
        (-2 * ox, 0),
        (-2 * ox, oy),
    ]
    .into_iter()
    .enumerate()
    {
        if is_different(at(dx, dy), c) {
            wide |= 1 << (8 + bit);
        }
    }
    let diagonal_bias = wide.count_ones() as i32 - 7;
    Quarter {
        w: n.map(|t| t.lin),
        pattern,
        d15: is_different(n[1], n[5]),
        d73: is_different(n[7], n[3]),
        d31: is_different(n[3], n[1]),
        d0: is_different(n[0], n[1]) || is_different(n[0], n[3]),
        diagonal: diagonal_bias <= 0,
        flat,
    }
}

const SQRT_5: f32 = 2.236_068;

/// How a quarter is drawn: the original's cases in its order, decided once per quarter (they
/// depend on the pattern and the neighbours only), the drawing per pixel in [`shade`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case {
    BlendLeft,
    BlendUp,
    Texel,
    BlendCorner,
    Edge08,
    Edge02,
    Round,
    Steep37,
    Steep49,
    Shallow8F,
    Shallow2A,
    BlendLeft2,
    BlendUp2,
    BlendDiagonal,
    Corner,
    Edge01,
    Edge00,
    Last,
}

fn case_of(q: &Quarter) -> Case {
    let p = |m: u32, r: u32| q.pattern & m == r;
    if (p(0xBF, 0x37) || p(0xDB, 0x13)) && q.d15 {
        return Case::BlendLeft;
    }
    if (p(0xDB, 0x49) || p(0xEF, 0x6D)) && q.d73 {
        return Case::BlendUp;
    }
    if (p(0x0B, 0x0B) || p(0xFE, 0x4A) || p(0xFE, 0x1A)) && q.d31 {
        return Case::Texel;
    }
    if (p(0x6F, 0x2A)
        || p(0x5B, 0x0A)
        || p(0xBF, 0x3A)
        || p(0xDF, 0x5A)
        || p(0x9F, 0x8A)
        || p(0xCF, 0x8A)
        || p(0xEF, 0x4E)
        || p(0x3F, 0x0E)
        || p(0xFB, 0x5A)
        || p(0xBB, 0x8A)
        || p(0x7F, 0x5A)
        || p(0xAF, 0x8A)
        || p(0xEB, 0x8A))
        && q.d31
    {
        return Case::BlendCorner;
    }
    if p(0x0B, 0x08) {
        return Case::Edge08;
    }
    if p(0x0B, 0x02) {
        return Case::Edge02;
    }
    if p(0x2F, 0x2F) {
        return Case::Round;
    }
    if p(0xBF, 0x37) || p(0xDB, 0x13) {
        return Case::Steep37;
    }
    if p(0xDB, 0x49) || p(0xEF, 0x6D) {
        return Case::Steep49;
    }
    if p(0xBF, 0x8F) || p(0x7E, 0x0E) {
        return Case::Shallow8F;
    }
    if p(0x7E, 0x2A) || p(0xEF, 0xAB) {
        return Case::Shallow2A;
    }
    if p(0x1B, 0x03) || p(0x4F, 0x43) || p(0x8B, 0x83) || p(0x6B, 0x43) {
        return Case::BlendLeft2;
    }
    if p(0x4B, 0x09) || p(0x8B, 0x89) || p(0x1F, 0x19) || p(0x3B, 0x19) {
        return Case::BlendUp2;
    }
    if p(0xFB, 0x6A)
        || p(0x6F, 0x6E)
        || p(0x3F, 0x3E)
        || p(0xFB, 0xFA)
        || p(0xDF, 0xDE)
        || p(0xDF, 0x1E)
    {
        return Case::BlendDiagonal;
    }
    if p(0x4F, 0x4B)
        || p(0x9F, 0x1B)
        || p(0x2F, 0x0B)
        || p(0xBE, 0x0A)
        || p(0xEE, 0x0A)
        || p(0x7E, 0x0A)
        || p(0xEB, 0x4B)
        || p(0x3B, 0x1B)
    {
        return Case::Corner;
    }
    if p(0x0B, 0x01) {
        return Case::Edge01;
    }
    if p(0x0B, 0x00) {
        return Case::Edge00;
    }
    Case::Last
}

/// The colour at (`px`, `py`) (0..=0.5 from the quarter's corner) of a quarter drawn as `case`;
/// `size`: an output pixel's diagonal in texels.
fn shade(q: &Quarter, case: Case, px: f32, py: f32, size: f32) -> Lin {
    let [w0, w1, _, w3, w4, _, _, _, _] = q.w;
    // The corner drawn as an edge between w1 and w3, used by several cases.
    let corner = || {
        if q.d0 {
            mix(w1, w3, py - px + 0.5)
        } else {
            mix(
                mix(sum3(w1, 0.375, w0, 0.25, w3, 0.375), w3, py * 2.0),
                w1,
                px * 2.0,
            )
        }
    };
    // From `r` to `s` across a line at `dist`, `edge` and `width` wide (in the original's
    // terms: below `edge - width / 2` r, above `edge + width / 2` s, between a blend).
    let across = |r: Lin, s: Lin, dist: f32, edge: f32, width: f32| {
        if dist < edge - width / 2.0 {
            r
        } else if dist > edge + width / 2.0 {
            s
        } else {
            mix(r, s, (dist - edge + width / 2.0) / width)
        }
    };
    match case {
        Case::BlendLeft | Case::BlendLeft2 => mix(w4, w3, 0.5 - px),
        Case::BlendUp | Case::BlendUp2 => mix(w4, w1, 0.5 - py),
        Case::Texel => w4,
        Case::BlendCorner => mix(w4, mix(w4, w0, 0.5 - px), 0.5 - py),
        Case::Edge08 => mix(
            mix(
                sum3(w0, 0.375, w1, 0.25, w4, 0.375),
                mix(w4, w1, 0.5),
                px * 2.0,
            ),
            w4,
            py * 2.0,
        ),
        Case::Edge02 => mix(
            mix(
                sum3(w0, 0.375, w3, 0.25, w4, 0.375),
                mix(w4, w3, 0.5),
                py * 2.0,
            ),
            w4,
            px * 2.0,
        ),
        Case::Round => {
            let dist = ((px - 0.5) * (px - 0.5) + (py - 0.5) * (py - 0.5)).sqrt();
            if dist < 0.5 - size / 2.0 {
                return w4;
            }
            across(w4, corner(), dist, 0.5, size)
        }
        Case::Steep37 => {
            // As the original: w1 beyond the line, blends of w3 and w4 before it.
            across(mix(w3, w4, px + 0.5), w1, px - 2.0 * py, 0.0, size * SQRT_5)
        }
        Case::Steep49 => {
            // As the original: blended by x here too.
            across(mix(w1, w4, px + 0.5), w3, py - 2.0 * px, 0.0, size * SQRT_5)
        }
        Case::Shallow8F => {
            let dist = px + 2.0 * py;
            let width = size * SQRT_5;
            if dist > 1.0 + width / 2.0 {
                return w4;
            }
            across(corner(), w4, dist, 1.0, width)
        }
        Case::Shallow2A => {
            let dist = py + 2.0 * px;
            let width = size * SQRT_5;
            if dist > 1.0 + width / 2.0 {
                return w4;
            }
            across(corner(), w4, dist, 1.0, width)
        }
        Case::BlendDiagonal => mix(w4, w0, (1.0 - px - py) / 2.0),
        Case::Corner => {
            let dist = px + py;
            if dist > 0.5 + size / 2.0 {
                return w4;
            }
            across(corner(), w4, dist, 0.5, size)
        }
        Case::Edge01 => mix(
            mix(w4, w3, 0.5 - px),
            mix(w1, mix(w1, w3, 0.5), 0.5 - px),
            0.5 - py,
        ),
        Case::Edge00 => mix(mix(w4, w3, 0.5 - px), mix(w1, w0, 0.5 - px), 0.5 - py),
        Case::Last => {
            let dist = px + py;
            if dist > 0.5 + size / 2.0 || !q.diagonal {
                return w4;
            }
            across(mix(w1, w3, py - px + 0.5), w4, dist, 0.5, size)
        }
    }
}

fn encode(c: Lin, g: &Gamma) -> Px {
    let a = c[3].clamp(0.0, 1.0);
    if a <= 0.0 {
        return [0; 4];
    }
    let ch = |v: f32| g.encode[((v / a).clamp(0.0, 1.0) * ENCODE_STEPS as f32 + 0.5) as usize];
    [ch(c[0]), ch(c[1]), ch(c[2]), (a * 255.0 + 0.5) as u8]
}

/// `src` (`width × height`) enlarged `factor` times.
pub fn scale(src: &[Px], width: usize, height: usize, factor: usize) -> Vec<Px> {
    scale_part(src, width, height, factor, (0, 0, width, height))
}

/// Of `src` enlarged `factor` times, only the texels `part` (x, y, width, height) cover:
/// `part.2 × factor` by `part.3 × factor` pixels. Texels outside `src` repeat its edge.
pub fn scale_part(
    src: &[Px],
    width: usize,
    height: usize,
    factor: usize,
    part: (usize, usize, usize, usize),
) -> Vec<Px> {
    let g = gamma();
    let texels: Vec<Texel> = src.iter().map(|&p| texel(p, g)).collect();
    let f = factor.max(1);
    let (x0, y0, pw, ph) = part;
    let ow = pw * f;
    let mut out = vec![[0u8; 4]; ow * ph * f];
    // An output pixel's diagonal, in texels.
    let size = std::f32::consts::SQRT_2 / f as f32;
    for ty in 0..ph {
        for tx in 0..pw {
            let (sx, sy) = ((x0 + tx) as i32, (y0 + ty) as i32);
            // The four quarters: towards the top left (offset +1, +1 in the original's terms),
            // top right, bottom left, bottom right.
            let quarters: [Quarter; 4] = [(1, 1), (-1, 1), (1, -1), (-1, -1)]
                .map(|(ox, oy)| quarter(&texels, width, height, sx, sy, ox, oy));
            let cases = [0, 1, 2, 3].map(|k| case_of(&quarters[k]));
            for j in 0..f {
                let fy = (j as f32 + 0.5) / f as f32;
                let (py, bottom) = if fy > 0.5 { (1.0 - fy, 2) } else { (fy, 0) };
                for i in 0..f {
                    let fx = (i as f32 + 0.5) / f as f32;
                    let (px, right) = if fx > 0.5 { (1.0 - fx, 1) } else { (fx, 0) };
                    let k = bottom + right;
                    let q = &quarters[k];
                    let c = match q.flat {
                        Some(raw) => raw,
                        None => encode(shade(q, cases[k], px, py, size), g),
                    };
                    out[(ty * f + j) * ow + tx * f + i] = c;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_picture_stays_flat_at_any_factor() {
        for f in [1, 2, 3, 4, 7, 15] {
            let src = vec![[30, 200, 90, 255]; 9];
            assert!(scale(&src, 3, 3, f)
                .iter()
                .all(|&p| p == [30, 200, 90, 255]));
        }
    }

    #[test]
    fn a_staircase_becomes_a_slope() {
        // A diagonal of dark on light: at 4× the step's corners take blends, so there are more
        // colours than the two, and the dark side keeps its colour away from the edge.
        let mut src = vec![[240, 240, 240, 255]; 64];
        for y in 0..8 {
            for x in 0..=y {
                src[y * 8 + x] = [20, 20, 20, 255];
            }
        }
        let out = scale(&src, 8, 8, 4);
        let colours: std::collections::HashSet<Px> = out.iter().copied().collect();
        assert!(colours.len() > 2, "{} colours", colours.len());
        assert_eq!(out[31 * 32], [20, 20, 20, 255]);
        assert_eq!(out[31], [240, 240, 240, 255]);
    }

    #[test]
    fn transparency_makes_no_fringe() {
        // An opaque block on transparency: no pixel is transparent with a colour, and every
        // opaque one has the block's colour.
        let mut src = vec![[255, 0, 255, 0]; 16];
        for y in 1..3 {
            for x in 1..3 {
                src[y * 4 + x] = [200, 100, 50, 255];
            }
        }
        for p in scale(&src, 4, 4, 6) {
            if p[3] == 0 {
                assert_eq!(p, [0, 0, 0, 0]);
            } else {
                // The block's colour (to a rounding step: blends are unpremultiplied).
                for (c, want) in p[..3].iter().zip([200u8, 100, 50]) {
                    assert!(c.abs_diff(want) <= 1, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn a_part_is_that_part_of_the_whole() {
        let src: Vec<Px> = (0..144u32)
            .map(|i| {
                let v = (i.wrapping_mul(2_654_435_761) >> 24) as u8 & 0xc0;
                [v, 255 - v, v / 2, 255]
            })
            .collect();
        let f = 5;
        let whole = scale(&src, 12, 12, f);
        let part = scale_part(&src, 12, 12, f, (2, 3, 8, 6));
        for y in 0..6 * f {
            for x in 0..8 * f {
                assert_eq!(part[y * 8 * f + x], whole[(3 * f + y) * 12 * f + 2 * f + x]);
            }
        }
    }
}
