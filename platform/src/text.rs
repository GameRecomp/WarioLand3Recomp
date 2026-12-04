// SPDX-License-Identifier: MIT
//! Proportional text for the outline font: lines the game draws across tiles (Wario Land 3's map
//! names), not a letter a tile. A frame's background is searched for plain areas in two colours
//! (a background and one ink); their ink is cut into lines (rows with ink) and pieces (columns
//! with ink), and each piece's shape looked up in a table (`lines.txt`: shape = its characters).
//! A line whose every piece is known is drawn again from the font, each piece fitted into the
//! place of the game's; any unknown piece keeps the line as the game drew it.

use rc_hw::tiles::{unpack, TileFrame, NONE};
use std::collections::HashMap;

/// The shapes of the game's proportional text, built in (`assets/packs/outline-font/lines.txt`).
pub const GAME_LINES: &str = include_str!("../../assets/packs/outline-font/lines.txt");

/// A piece's shape → its characters.
#[derive(Debug, Default, Clone)]
pub struct LineTable(HashMap<u64, String>);

impl LineTable {
    /// `<shape> = <characters>` lines, `#` comments.
    pub fn parse(text: &str) -> LineTable {
        let mut t = HashMap::new();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("");
            if let Some((h, c)) = line.split_once('=') {
                if let (Ok(h), c) = (u64::from_str_radix(h.trim(), 16), c.trim()) {
                    if !c.is_empty() {
                        t.insert(h, c.to_string());
                    }
                }
            }
        }
        LineTable(t)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A piece's shape: FNV-1a 64 over its width, its height and each row as two bytes (bit x for
/// column x, low byte first).
pub fn shape_key(width: usize, rows: &[u16]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |b: u8| h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    eat(width as u8);
    eat(rows.len() as u8);
    for r in rows {
        eat(*r as u8);
        eat((*r >> 8) as u8);
    }
    h
}

/// What a tile of a recognised line shows: its background, and the pieces over it in the ink,
/// each its characters and its place (x0, y0, x1, y1) in the tile's pixels (beyond 0..8 where a
/// piece reaches into the next tile).
#[derive(Debug, Clone, PartialEq)]
pub struct TileText {
    pub background: u32,
    pub ink: u32,
    pub pieces: Vec<(String, [f32; 4])>,
}

impl TileText {
    /// A hash for the atlas (never 0, which means no context there).
    pub fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |bytes: &[u8]| {
            for &b in bytes {
                h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        };
        eat(&self.background.to_le_bytes());
        eat(&self.ink.to_le_bytes());
        for (s, b) in &self.pieces {
            eat(s.as_bytes());
            eat(&[0xff]);
            for v in b {
                eat(&v.to_le_bytes());
            }
        }
        h | 1
    }
}

/// A tile's colours as it uses them: one, or two.
type Colours = (u32, Option<u32>);

/// A tile in its place: its top left corner in the frame and its number there.
pub type Place = (i32, i32, u16);

/// The frame's tile places that show recognised text, and what they show.
pub fn find(frame: &TileFrame, table: &LineTable) -> HashMap<Place, TileText> {
    let mut out = HashMap::new();
    if table.is_empty() || !frame.valid {
        return out;
    }
    let (w, h) = (frame.width, frame.height);
    // Each tile's colours as used: one or two, else none (not text).
    let colours: Vec<Option<Colours>> = frame
        .tiles
        .iter()
        .map(|k| {
            let mut c: Vec<u32> = Vec::new();
            for y in 0..8 {
                for x in 0..8 {
                    let v = k.colors[usize::from(k.index(x, y))];
                    if !c.contains(&v) {
                        if c.len() == 2 {
                            return None;
                        }
                        c.push(v);
                    }
                }
            }
            Some((c[0], c.get(1).copied()))
        })
        .collect();
    // Each pixel's tile place (an index into `places`), the places in one or two colours; looked
    // up once a run of a tile's pixels on a row.
    const NO: u32 = u32::MAX;
    let mut place_of = vec![NO; w * h];
    let mut places: Vec<((i32, i32), u16, Colours)> = Vec::new();
    let mut index: HashMap<(i32, i32), u32> = HashMap::new();
    for y in 0..h {
        let mut last: Option<(u16, u8, u8, u32)> = None;
        for x in 0..w {
            let v = frame.bg[y * w + x];
            if v == NONE {
                last = None;
                continue;
            }
            let (t, tx, ty) = unpack(v);
            if let Some((lt, ltx, lty, i)) = last {
                if lt == t && lty == ty && ltx + 1 == tx {
                    place_of[y * w + x] = i;
                    last = Some((t, tx, ty, i));
                    continue;
                }
            }
            last = None;
            let Some(c) = colours[usize::from(t)] else {
                continue;
            };
            let p = (x as i32 - i32::from(tx), y as i32 - i32::from(ty));
            let i = *index.entry(p).or_insert_with(|| {
                places.push((p, t, c));
                (places.len() - 1) as u32
            });
            if places[i as usize].1 != t {
                continue;
            }
            place_of[y * w + x] = i;
            last = Some((t, tx, ty, i));
        }
    }
    // Areas: places joined side by side (8 pixels apart), each with its colours.
    let mut area_of = vec![NO; places.len()];
    let mut areas: Vec<Vec<u32>> = Vec::new();
    for start in 0..places.len() as u32 {
        if area_of[start as usize] != NO {
            continue;
        }
        let n = areas.len() as u32;
        let mut todo = vec![start];
        let mut members = Vec::new();
        area_of[start as usize] = n;
        while let Some(i) = todo.pop() {
            members.push(i);
            let p = places[i as usize].0;
            for d in [(8, 0), (-8, 0), (0, 8), (0, -8)] {
                if let Some(&j) = index.get(&(p.0 + d.0, p.1 + d.1)) {
                    if area_of[j as usize] == NO {
                        area_of[j as usize] = n;
                        todo.push(j);
                    }
                }
            }
        }
        areas.push(members);
    }
    for (n, members) in areas.iter().enumerate() {
        // The background: in every place of the area; the ink: the one other colour.
        let mut counts: HashMap<u32, usize> = HashMap::new();
        for &i in members {
            let (_, _, (a, b)) = places[i as usize];
            *counts.entry(a).or_default() += 1;
            if let Some(b) = b {
                *counts.entry(b).or_default() += 1;
            }
        }
        if counts.len() != 2 {
            continue;
        }
        let n = n as u32;
        let mut both: Vec<(u32, usize)> = counts.into_iter().collect();
        both.sort_by_key(|&(c, k)| (std::cmp::Reverse(k), c));
        let (background, ink) = (both[0].0, both[1].0);
        if both[0].1 != members.len() {
            continue;
        }
        // The area's ink as a picture.
        let at = |i: &u32| places[*i as usize].0;
        let x0 = members.iter().map(|i| at(i).0).min().unwrap_or(0).max(0);
        let y0 = members.iter().map(|i| at(i).1).min().unwrap_or(0).max(0);
        let x1 = (members.iter().map(|i| at(i).0).max().unwrap_or(0) + 8).min(w as i32);
        let y1 = (members.iter().map(|i| at(i).1).max().unwrap_or(0) + 8).min(h as i32);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let (aw, ah) = ((x1 - x0) as usize, (y1 - y0) as usize);
        let mut inked = vec![false; aw * ah];
        for y in 0..ah {
            for x in 0..aw {
                let at = (y + y0 as usize) * w + x + x0 as usize;
                let i = place_of[at];
                if i != NO && area_of[i as usize] == n {
                    inked[y * aw + x] = bg_colour(frame, at) == Some(ink);
                }
            }
        }
        let mut pieces = Vec::new();
        for (ry0, ry1) in bands(&inked, aw, ah) {
            match line(&inked, aw, ry0, ry1, table) {
                Some(found) => pieces.extend(found),
                None => continue,
            }
        }
        if pieces.is_empty() {
            continue;
        }
        // Each place of the area that a piece reaches: the pieces in its own pixels.
        for &i in members {
            let (p, t, _) = places[i as usize];
            let (px, py) = ((p.0 - x0) as f32, (p.1 - y0) as f32);
            let mine: Vec<(String, [f32; 4])> = pieces
                .iter()
                .filter(|(_, b)| b[0] < px + 8.0 && b[2] > px && b[1] < py + 8.0 && b[3] > py)
                .map(|(s, b)| (s.clone(), [b[0] - px, b[1] - py, b[2] - px, b[3] - py]))
                .collect();
            if !mine.is_empty() {
                out.insert(
                    (p.0, p.1, t),
                    TileText {
                        background,
                        ink,
                        pieces: mine,
                    },
                );
            }
        }
    }
    out
}

/// A short name for what [`find`] looks at: the background layer and its tiles (their pixels
/// and colours).
pub fn layer_hash(frame: &TileFrame) -> u64 {
    let mut h = (frame.width as u64) << 32 | frame.height as u64;
    let mut add = |w: u64| h = (h.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95);
    for pair in frame.bg.chunks(2) {
        add(u64::from(pair[0]) | pair.get(1).map_or(0, |&v| u64::from(v) << 32));
    }
    for k in &frame.tiles {
        for d in k.data.chunks(8) {
            add(u64::from_le_bytes(d.try_into().expect("8 bytes")));
        }
        for c in k.colors.chunks(2) {
            add(u64::from(c[0]) | u64::from(c[1]) << 32);
        }
        add(u64::from(k.transparent));
    }
    h
}

/// The background's colour at `at` (objects over it do not count).
fn bg_colour(frame: &TileFrame, at: usize) -> Option<u32> {
    let v = frame.bg[at];
    if v == NONE {
        return None;
    }
    let (t, tx, ty) = unpack(v);
    let k = &frame.tiles[usize::from(t)];
    Some(k.colors[usize::from(k.index(usize::from(tx), usize::from(ty)))])
}

/// Runs of rows with ink.
fn bands(inked: &[bool], w: usize, h: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut y = 0;
    while y < h {
        if inked[y * w..(y + 1) * w].iter().any(|&b| b) {
            let s = y;
            while y < h && inked[y * w..(y + 1) * w].iter().any(|&b| b) {
                y += 1;
            }
            out.push((s, y));
        } else {
            y += 1;
        }
    }
    out
}

/// The pieces of the line in rows `y0..y1`, with their characters and places, if every piece is
/// known and there are at least two.
fn line(
    inked: &[bool],
    w: usize,
    y0: usize,
    y1: usize,
    table: &LineTable,
) -> Option<Vec<(String, [f32; 4])>> {
    let column = |x: usize| (y0..y1).any(|y| inked[y * w + x]);
    let mut out = Vec::new();
    let mut x = 0;
    while x < w {
        if !column(x) {
            x += 1;
            continue;
        }
        let s = x;
        while x < w && column(x) {
            x += 1;
        }
        if x - s > 16 {
            return None;
        }
        let rows: Vec<usize> = (y0..y1)
            .filter(|&y| (s..x).any(|c| inked[y * w + c]))
            .collect();
        let (a, b) = (rows[0], rows[rows.len() - 1] + 1);
        let bits: Vec<u16> = (a..b)
            .map(|y| {
                (s..x)
                    .filter(|&c| inked[y * w + c])
                    .fold(0u16, |m, c| m | 1 << (c - s))
            })
            .collect();
        let text = table.0.get(&shape_key(x - s, &bits))?;
        out.push((text.clone(), [s as f32, a as f32, x as f32, b as f32]));
    }
    (out.len() >= 2).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_hw::tiles::{pack, TileKey};

    /// A tile of two colours (1 white background, 3 black ink) from 8 rows of bits (bit 7 the
    /// left).
    fn tile(rows: [u8; 8]) -> TileKey {
        let mut data = [0u8; 16];
        for (y, r) in rows.iter().enumerate() {
            data[y * 2] = 0xff;
            data[y * 2 + 1] = *r;
        }
        TileKey {
            data,
            colors: [0, 0xffffff, 0x777777, 0x000000],
            transparent: false,
        }
    }

    #[test]
    fn a_line_across_tiles_is_found_and_unknown_shapes_are_left() {
        // "Il" across two tiles: an I (3 wide: top, stem, bottom) and an l touching the next
        // tile's first column, then a plain tile.
        let i = [
            0u8,
            0b1110_0000,
            0b0100_0000,
            0b0100_0000,
            0b0100_0000,
            0b1110_0000,
            0,
            0,
        ];
        let l = [
            0u8,
            0b0000_0001,
            0b0000_0001,
            0b0000_0001,
            0b0000_0001,
            0b0000_0001,
            0,
            0,
        ];
        let both: [u8; 8] = std::array::from_fn(|y| i[y] | l[y]);
        let mut f = TileFrame::new(24, 8);
        f.clear();
        let a = f.id(tile(both));
        let b = f.id(tile([0; 8]));
        for y in 0..8 {
            for x in 0..24 {
                let t = if x < 8 { a } else { b };
                f.bg[y * 24 + x] = pack(t, (x % 8) as u8, y as u8);
            }
        }
        let key_i = shape_key(3, &[0b111, 0b010, 0b010, 0b010, 0b111]);
        let key_l = shape_key(1, &[1, 1, 1, 1, 1]);
        let table = LineTable::parse(&format!("{key_i:016x} = I\n{key_l:016x} = l\n"));
        let found = find(&f, &table);
        let t = &found[&(0, 0, a)];
        assert_eq!(t.background, 0xffffff);
        assert_eq!(t.ink, 0);
        assert_eq!(
            t.pieces,
            vec![
                ("I".to_string(), [0.0, 1.0, 3.0, 6.0]),
                ("l".to_string(), [7.0, 1.0, 8.0, 6.0])
            ]
        );
        assert_eq!(found.len(), 1, "the plain tiles show no piece");
        // Without the l, the line is left as the game drew it.
        let table = LineTable::parse(&format!("{key_i:016x} = I\n"));
        assert!(find(&f, &table).is_empty());
    }

    #[test]
    fn the_built_in_table_reads() {
        let t = LineTable::parse(GAME_LINES);
        assert!(t.0.len() > 50);
        assert!(t.0.values().any(|s| s == "Th"));
    }
}
