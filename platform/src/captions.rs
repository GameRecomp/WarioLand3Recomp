// SPDX-License-Identifier: MIT
//! Translations drawn over the game's own text (docs/PLAN.md M6e). The game module knows where
//! the game's text is (read from the player's cartridge at the start, never kept in the project)
//! and gives it as [`Message`]s: each a grid of tile shapes as the game draws it, an id, and the
//! part of the screen a translation may take. Each frame the background's tiles are compared
//! with them: a message is found where its tiles show in the same arrangement, also while the
//! game is still typing it (a prefix of it, the rest blank). Its translation (a text file of our
//! own, [`Translation`]) is then set in the outline font over that part, typed out as far as the
//! game has typed the original, each tile of it a [`TileText`] for the atlas. A message without a
//! translation, and text no message knows, stay as the game drew them.

use crate::text::{Place, TileText};
use rc_hw::tiles::{unpack, TileFrame, NONE};
use std::collections::{HashMap, HashSet};

/// A tile's shape as messages name it: FNV-1a 64 over its 16 bytes (`TileKey::shape_hash`'s
/// number).
pub fn shape(data: &[u8; 16]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Whether a tile's pixels are all one colour (a blank cell of text).
pub fn is_blank(data: &[u8; 16]) -> bool {
    data.chunks(2).all(|r| r[0] == data[0] && r[1] == data[1])
        && (data[0] == 0 || data[0] == 0xff)
        && (data[1] == 0 || data[1] == 0xff)
}

/// How a translation is set into its part of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Lines of text on the rows of cells, 8 pixels apart, capitals 7 pixels tall (the game's
    /// talk boxes); more lines than rows make the text smaller.
    Rows,
    /// One line as tall as the original's ink, from its left edge (a name drawn as a picture);
    /// narrowed when too wide.
    Line,
}

/// A piece of the game's text.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    /// The id the translation files use (a place in the cartridge or a level's code).
    pub id: String,
    /// The tiles as the game draws them, row by row 8 pixels apart: each its shape ([`shape`]),
    /// none where blank or where anything may show.
    pub cells: Vec<Vec<Option<u64>>>,
    /// The part the translation takes, in cells from the cells' top left: column, row, columns,
    /// rows.
    pub area: [u8; 4],
    pub style: Style,
    /// Whether the game types it out a character at a time (else it shows whole).
    pub typed: bool,
}

/// One language's texts by id: `id = text` lines, `\n` for a line break, `#` lines comments.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Translation(HashMap<String, String>);

impl Translation {
    /// The file's texts; an error names the first line that is not `id = text` or repeats an id.
    pub fn parse(text: &str) -> Result<Translation, String> {
        let mut t = HashMap::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((id, value)) = line.split_once('=') else {
                return Err(format!("line {}: not `id = text`", n + 1));
            };
            let (id, value) = (id.trim(), value.trim());
            if id.is_empty() || value.is_empty() {
                return Err(format!("line {}: an id and a text", n + 1));
            }
            if t.insert(id.to_string(), value.replace("\\n", "\n"))
                .is_some()
            {
                return Err(format!("line {}: {id} again", n + 1));
            }
        }
        Ok(Translation(t))
    }

    pub fn get(&self, id: &str) -> Option<&str> {
        self.0.get(id).map(String::as_str)
    }

    /// The ids, in no order.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The texts, in no order.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        self.0.values().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The game's messages and the translations of them (by language code: `de`, `es`, ...).
#[derive(Debug, Clone, Default)]
pub struct Captions {
    pub messages: Vec<Message>,
    pub languages: Vec<(String, Translation)>,
}

impl Captions {
    pub fn translation(&self, code: &str) -> Option<&Translation> {
        self.languages
            .iter()
            .find(|(c, _)| c == code)
            .map(|(_, t)| t)
    }
}

/// A message found in a frame: where its top left cell is, how many of its tiles show of how
/// many; `ambiguous` when the tiles shown so far begin more than one message there (nothing
/// is drawn but blanks over them until it is clear which).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub message: usize,
    pub origin: (i32, i32),
    pub shown: usize,
    pub total: usize,
    pub ambiguous: bool,
}

/// Finds messages in frames, remembering which was where in the frame before (a page that
/// begins as another does is the one shown there before, or the one after it).
#[derive(Debug, Default)]
pub struct Matcher {
    /// Message indices by the shape of their first tile, with that tile's cell.
    anchors: HashMap<u64, Vec<(usize, i32, i32)>>,
    count: usize,
    /// The message last found at each place, and how much of it showed.
    last: HashMap<(i32, i32), (usize, usize)>,
}

/// A frame's tile places: each place's tile number, its shape and whether it is blank.
struct Grid {
    at: HashMap<(i32, i32), (u16, u64, bool)>,
}

impl Grid {
    fn of(frame: &TileFrame) -> Grid {
        let shapes: Vec<(u64, bool)> = frame
            .tiles
            .iter()
            .map(|k| (shape(&k.data), uniform(k)))
            .collect();
        let mut at = HashMap::new();
        for (i, &v) in frame.bg.iter().enumerate() {
            if v == NONE {
                continue;
            }
            let (t, tx, ty) = unpack(v);
            // A tile's place by its top left pixel (text is never cut by the screen's edge).
            if tx != 0 || ty != 0 {
                continue;
            }
            let (x, y) = ((i % frame.width) as i32, (i / frame.width) as i32);
            let (s, b) = shapes[usize::from(t)];
            at.entry((x, y)).or_insert((t, s, b));
        }
        Grid { at }
    }
}

/// Whether a tile shows one colour only.
fn uniform(k: &rc_hw::tiles::TileKey) -> bool {
    let c = k.colors[usize::from(k.index(0, 0))];
    (0..8).all(|y| (0..8).all(|x| k.colors[usize::from(k.index(x, y))] == c))
}

impl Matcher {
    fn index(&mut self, messages: &[Message]) {
        if self.count == messages.len() && !self.anchors.is_empty() {
            return;
        }
        self.anchors.clear();
        self.last.clear();
        self.count = messages.len();
        for (i, m) in messages.iter().enumerate() {
            let first = m.cells.iter().enumerate().find_map(|(r, row)| {
                row.iter()
                    .enumerate()
                    .find_map(|(c, s)| s.map(|s| (s, c as i32, r as i32)))
            });
            if let Some((s, c, r)) = first {
                self.anchors.entry(s).or_default().push((i, c, r));
            }
        }
    }

    /// The messages the frame shows.
    pub fn find(&mut self, frame: &TileFrame, messages: &[Message]) -> Vec<Found> {
        self.index(messages);
        let grid = Grid::of(frame);
        self.find_in(&grid, messages)
    }

    fn find_in(&mut self, grid: &Grid, messages: &[Message]) -> Vec<Found> {
        // Every message whose first tile shows somewhere, checked there.
        let mut candidates: Vec<Found> = Vec::new();
        let mut places: Vec<&(i32, i32)> = grid.at.keys().collect();
        places.sort_unstable();
        for &(x, y) in places {
            let (_, s, blank) = grid.at[&(x, y)];
            if blank {
                continue;
            }
            for &(m, c, r) in self.anchors.get(&s).map(Vec::as_slice).unwrap_or(&[]) {
                let origin = (x - 8 * c, y - 8 * r);
                if let Some((shown, total)) = check(grid, &messages[m], origin) {
                    candidates.push(Found {
                        message: m,
                        origin,
                        shown,
                        total,
                        ambiguous: false,
                    });
                }
            }
        }
        // At each place the message most shown; of several, a whole one, else the one there
        // before while it grows, or the one after it (the game typing its next page), else none
        // yet (ambiguous).
        let mut by_origin: HashMap<(i32, i32), Vec<Found>> = HashMap::new();
        for f in candidates {
            by_origin.entry(f.origin).or_default().push(f);
        }
        let mut chosen: Vec<Found> = Vec::new();
        for (origin, mut list) in by_origin {
            let best = list.iter().map(|f| f.shown).max().unwrap_or(0);
            list.retain(|f| f.shown == best);
            list.sort_by_key(|f| f.message);
            let pick = if list.len() == 1 {
                Some(list[0])
            } else if let Some(f) = list.iter().find(|f| f.shown == f.total) {
                Some(*f)
            } else {
                let before = self.last.get(&origin).copied();
                let same = |f: &&Found| before.is_some_and(|(b, _)| f.message == b);
                let grows = |f: &&Found| before.is_some_and(|(_, s)| f.shown >= s);
                let next = |f: &&Found| before.is_some_and(|(b, _)| f.message == b + 1);
                list.iter()
                    .find(|f| same(f) && grows(f))
                    .or_else(|| list.iter().find(next))
                    .or_else(|| list.iter().find(same))
                    .copied()
            };
            chosen.push(pick.unwrap_or(Found {
                ambiguous: true,
                ..list[0]
            }));
        }
        // Where two overlap, the one with more shown (a short message matching the start of a
        // line of a longer one).
        chosen.sort_by_key(|f| {
            (
                std::cmp::Reverse(f.shown),
                std::cmp::Reverse(f.total),
                f.origin,
                f.message,
            )
        });
        let mut taken: HashSet<(i32, i32)> = HashSet::new();
        let mut out = Vec::new();
        for f in chosen {
            let cells = cells_of(&messages[f.message], f.origin);
            if cells.iter().any(|p| taken.contains(p)) {
                continue;
            }
            taken.extend(cells);
            out.push(f);
        }
        for f in out.iter().filter(|f| !f.ambiguous) {
            self.last.insert(f.origin, (f.message, f.shown));
        }
        out.sort_by_key(|f| (f.origin.1, f.origin.0, f.message));
        out
    }
}

/// The places of a message's tiles with `origin` its top left.
fn cells_of(m: &Message, origin: (i32, i32)) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for (r, row) in m.cells.iter().enumerate() {
        for (c, s) in row.iter().enumerate() {
            if s.is_some() {
                out.push((origin.0 + 8 * c as i32, origin.1 + 8 * r as i32));
            }
        }
    }
    out
}

/// Whether the message shows at `origin`: its tiles there in reading order, then (while typed)
/// only blanks; how many show of how many.
fn check(grid: &Grid, m: &Message, origin: (i32, i32)) -> Option<(usize, usize)> {
    let (mut shown, mut total, mut typing) = (0, 0, true);
    for (r, row) in m.cells.iter().enumerate() {
        for (c, s) in row.iter().enumerate() {
            let Some(s) = s else { continue };
            total += 1;
            let here = grid
                .at
                .get(&(origin.0 + 8 * c as i32, origin.1 + 8 * r as i32));
            let (shape, blank) = here.map_or((0, true), |&(_, s, b)| (s, b));
            if typing && shape == *s {
                shown += 1;
                continue;
            }
            if !blank {
                return None;
            }
            typing = false;
        }
    }
    (shown > 0 && (m.typed || shown == total)).then_some((shown, total))
}

/// How a translation's characters are measured and drawn: the outline font, without the atlas.
pub trait Measure {
    /// The scale (`PxScale`'s height) that makes capitals `cap` pixels tall.
    fn scale_for_cap(&self, cap: f32) -> f32;
    /// Each character's advance and ink box (x0, y0, x1, y1 from the pen on the baseline, y
    /// down) at the scale (x, y).
    fn glyph(&self, ch: char, scale: (f32, f32)) -> (f32, Option<[f32; 4]>);
}

/// The pixels of a frame's text found, drawn again: each place of a found message's area (with
/// a translation) as a [`TileText`] with the translation's characters in it.
pub fn draw(
    frame: &TileFrame,
    found: &[Found],
    messages: &[Message],
    translation: &Translation,
    measure: &dyn Measure,
) -> HashMap<Place, TileText> {
    let grid = Grid::of(frame);
    // Each found message's tiles with its colours, and every character set: a character
    // reaching into a neighbour's tiles (an accent, a tail below the line) is drawn there too.
    let mut tiles: Vec<((i32, i32), u16, u32, u32)> = Vec::new();
    let mut all: Vec<(String, [f32; 4])> = Vec::new();
    for f in found {
        let m = &messages[f.message];
        let Some(text) = translation.get(&m.id) else {
            continue;
        };
        let [ac, ar, cols, rows] = m.area.map(i32::from);
        let (x0, y0) = (f.origin.0 + 8 * ac, f.origin.1 + 8 * ar);
        let (w, h) = (8 * cols, 8 * rows);
        let typed: Vec<(i32, i32)> = cells_of(m, f.origin)
            .into_iter()
            .filter(|p| grid.at.get(p).is_some_and(|&(_, _, b)| !b))
            .collect();
        let Some((background, ink)) = colours(frame, &grid, &typed) else {
            continue;
        };
        let pieces = if f.ambiguous {
            Vec::new()
        } else {
            let all = text.chars().filter(|c| *c != '\n').count();
            let n = if f.shown >= f.total {
                all
            } else {
                (all * f.shown).div_ceil(f.total.max(1))
            };
            match m.style {
                Style::Rows => set_rows(text, n, [x0, y0, w, h], measure),
                Style::Line => {
                    // The original's ink in the area (not the code beside it).
                    let inside: Vec<(i32, i32)> = typed
                        .iter()
                        .copied()
                        .filter(|p| p.0 >= x0 && p.0 < x0 + w && p.1 >= y0 && p.1 < y0 + h)
                        .collect();
                    let Some(b) = ink_box(frame, &grid, &inside, background) else {
                        continue;
                    };
                    set_line(text, n, b, (x0 + w) as f32, measure)
                }
            }
        };
        // Ambiguous: blanks over the tiles shown only; else the whole area.
        let places: Vec<(i32, i32)> = if f.ambiguous {
            typed
        } else {
            (0..rows)
                .flat_map(|r| (0..cols).map(move |c| (x0 + 8 * c, y0 + 8 * r)))
                .collect()
        };
        for p in places {
            if let Some(&(t, _, _)) = grid.at.get(&p) {
                tiles.push((p, t, background, ink));
            }
        }
        all.extend(pieces);
    }
    let mut out = HashMap::new();
    for (p, t, background, ink) in tiles {
        let (px, py) = (p.0 as f32, p.1 as f32);
        let mine = all
            .iter()
            .filter(|(_, b)| b[0] < px + 8.0 && b[2] > px && b[1] < py + 8.0 && b[3] > py)
            .map(|(s, b)| (s.clone(), [b[0] - px, b[1] - py, b[2] - px, b[3] - py]))
            .collect();
        out.insert(
            (p.0, p.1, t),
            TileText {
                background,
                ink,
                pieces: mine,
                translated: true,
            },
        );
    }
    out
}

/// The background (the colour of the blank tiles, else the most used) and the ink (the other
/// colour used most by the tiles shown) of a found message.
fn colours(frame: &TileFrame, grid: &Grid, typed: &[(i32, i32)]) -> Option<(u32, u32)> {
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for p in typed {
        let k = &frame.tiles[usize::from(grid.at[p].0)];
        for y in 0..8 {
            for x in 0..8 {
                *counts
                    .entry(k.colors[usize::from(k.index(x, y))])
                    .or_default() += 1;
            }
        }
    }
    let mut by_use: Vec<(u32, usize)> = counts.into_iter().collect();
    by_use.sort_by_key(|&(c, n)| (std::cmp::Reverse(n), c));
    let background = by_use.first()?.0;
    let ink = by_use.get(1).map_or(background ^ 0x00ff_ffff, |c| c.0);
    Some((background, ink))
}

/// The box (x0, y0, x1, y1) of the ink of the tiles shown.
fn ink_box(
    frame: &TileFrame,
    grid: &Grid,
    typed: &[(i32, i32)],
    background: u32,
) -> Option<[f32; 4]> {
    let mut b: Option<[i32; 4]> = None;
    for p in typed {
        let k = &frame.tiles[usize::from(grid.at[p].0)];
        for y in 0..8 {
            for x in 0..8 {
                if k.colors[usize::from(k.index(x, y))] != background {
                    let (px, py) = (p.0 + x as i32, p.1 + y as i32);
                    b = Some(match b {
                        None => [px, py, px + 1, py + 1],
                        Some(o) => [
                            o[0].min(px),
                            o[1].min(py),
                            o[2].max(px + 1),
                            o[3].max(py + 1),
                        ],
                    });
                }
            }
        }
    }
    b.map(|b| b.map(|v| v as f32))
}

/// Capitals' height in the talk boxes' rows, the baseline's place in a row, and the rows' pitch
/// (the game's capitals are 7 pixels tall on its baseline at 7, but it has no letters below
/// the line nor accents: a little smaller, they fit the row).
const CAP: f32 = 6.5;
const BASE: f32 = 6.4;
const PITCH: f32 = 8.0;
/// How far text may shrink to fit (of its size), and how far a line may narrow.
const SMALLEST: f32 = 0.5;
const NARROWEST: f32 = 0.5;

/// The words of `text` in lines no wider than `width` at `scale` (`\n` breaks a line; a word
/// wider than a line is broken where it must).
fn wrap(text: &str, width: f32, scale: (f32, f32), measure: &dyn Measure) -> Vec<String> {
    let advance = |s: &str| -> f32 { s.chars().map(|c| measure.glyph(c, scale).0).sum() };
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            let with = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if advance(&with) <= width || line.is_empty() && advance(word) <= width {
                line = with;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            // A word wider than the line: as many characters as fit, then the rest.
            let mut rest = word.to_string();
            while advance(&rest) > width {
                let mut cut = String::new();
                for c in rest.chars() {
                    if !cut.is_empty() && advance(&format!("{cut}{c}")) > width {
                        break;
                    }
                    cut.push(c);
                }
                rest = rest[cut.len()..].to_string();
                lines.push(cut);
            }
            line = rest;
        }
        lines.push(line);
    }
    lines
}

/// The first `n` characters of `text` set in rows over `area` (x, y, width, height): each
/// character with its ink box in the frame's pixels.
fn set_rows(
    text: &str,
    n: usize,
    area: [i32; 4],
    measure: &dyn Measure,
) -> Vec<(String, [f32; 4])> {
    let [x0, y0, w, h] = area.map(|v| v as f32);
    let mut size = 1.0;
    let mut lines;
    loop {
        let s = measure.scale_for_cap(CAP * size);
        lines = wrap(text, w, (s, s), measure);
        if lines.len() as f32 * PITCH * size <= h + 0.5 || size <= SMALLEST {
            break;
        }
        size -= 0.05;
    }
    let s = measure.scale_for_cap(CAP * size);
    let pitch = PITCH * size;
    // Lines fewer than the rows at a smaller size: spread over the area's height as the
    // game's are, from its top.
    let mut out = Vec::new();
    let mut left = n;
    for (i, line) in lines.iter().enumerate() {
        let base = y0 + i as f32 * pitch + BASE * size;
        let mut pen = x0;
        for c in line.chars() {
            if left == 0 {
                return out;
            }
            left -= 1;
            let (adv, ink) = measure.glyph(c, (s, s));
            if let Some(b) = ink {
                out.push((
                    c.to_string(),
                    [pen + b[0], base + b[1], pen + b[2], base + b[3]],
                ));
            }
            pen += adv;
        }
        // The line's break counts as the space it took.
        left = left.saturating_sub(1);
    }
    out
}

/// The first `n` characters of `text` set as one line over the original's ink box `b`, from its
/// left edge to `right` at most.
fn set_line(
    text: &str,
    n: usize,
    b: [f32; 4],
    right: f32,
    measure: &dyn Measure,
) -> Vec<(String, [f32; 4])> {
    let text = text.replace('\n', " ");
    let cap = b[3] - b[1];
    let s = measure.scale_for_cap(cap);
    let width: f32 = text.chars().map(|c| measure.glyph(c, (s, s)).0).sum();
    let room = (right - b[0]).max(1.0);
    // Narrowed to fit, then smaller as well if that is not enough.
    let narrow = (room / width).clamp(NARROWEST, 1.0);
    let smaller = (room / (width * narrow)).min(1.0);
    let scale = (s * narrow * smaller, s * smaller);
    let base = b[3];
    let mut pen = b[0];
    let mut out = Vec::new();
    for c in text.chars().take(n) {
        let (adv, ink) = measure.glyph(c, scale);
        if let Some(g) = ink {
            out.push((
                c.to_string(),
                [pen + g[0], base + g[1], pen + g[2], base + g[3]],
            ));
        }
        pen += adv;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_hw::tiles::{pack, TileKey};

    /// A glyph of 8 rows (bit 7 the left), ink colour 3 on colour 0.
    fn tile(seed: u8) -> [u8; 16] {
        let mut d = [0u8; 16];
        for y in 0..7 {
            let row = seed.rotate_left(y as u32) | 0x81;
            d[y * 2] = row;
            d[y * 2 + 1] = row;
        }
        d
    }

    const BLANK: [u8; 16] = [0; 16];

    /// A row of tiles from cell (x, y) on (none: blank).
    type Row = (i32, i32, Vec<Option<[u8; 16]>>);

    /// A frame with rows of tiles (none: blank) at cell (cx, cy) on.
    fn frame(rows: &[Row]) -> TileFrame {
        let mut f = TileFrame::new(160, 64);
        f.clear();
        let blank = f.id(TileKey {
            data: BLANK,
            colors: [0, 0x555555, 0xaaaaaa, 0xffffff],
            transparent: false,
        });
        // Blank tiles everywhere, the rows over them.
        for y in 0..64 {
            for x in 0..160 {
                f.bg[y * 160 + x] = pack(blank, (x % 8) as u8, (y % 8) as u8);
            }
        }
        for (cx, cy, cells) in rows {
            for (i, c) in cells.iter().enumerate() {
                let Some(d) = c else { continue };
                let id = f.id(TileKey {
                    data: *d,
                    colors: [0, 0x555555, 0xaaaaaa, 0xffffff],
                    transparent: false,
                });
                let (x0, y0) = ((cx + i as i32) * 8, cy * 8);
                for y in 0..8 {
                    for x in 0..8 {
                        f.bg[(y0 as usize + y) * 160 + x0 as usize + x] =
                            pack(id, x as u8, y as u8);
                    }
                }
            }
        }
        f
    }

    fn message(id: &str, rows: &[Vec<Option<[u8; 16]>>]) -> Message {
        Message {
            id: id.into(),
            cells: rows
                .iter()
                .map(|r| r.iter().map(|c| c.map(|d| shape(&d))).collect())
                .collect(),
            area: [0, 0, 16, 3],
            style: Style::Rows,
            typed: true,
        }
    }

    #[test]
    fn a_translation_file_reads() {
        let t = Translation::parse("# a comment\n\nab:1234#1 = Eins\\nZwei\nN1=Drei\n").unwrap();
        assert_eq!(t.get("ab:1234#1"), Some("Eins\nZwei"));
        assert_eq!(t.get("N1"), Some("Drei"));
        assert_eq!(t.len(), 2);
        assert!(Translation::parse("N1 = a\nN1 = b\n").is_err());
        assert!(Translation::parse("N1\n").is_err());
        assert!(Translation::parse("N1 = \n").is_err());
    }

    #[test]
    fn a_typed_message_is_found_by_its_beginning_and_pages_follow_each_other() {
        let (a, b, c, d) = (Some(tile(1)), Some(tile(2)), Some(tile(3)), Some(tile(4)));
        // Two pages that begin alike (a b ...), a third.
        let messages = vec![
            message("p1", &[vec![a, b, c], vec![d]]),
            message("p2", &[vec![a, b, d]]),
            message("p3", &[vec![c, None, d]]),
        ];
        let mut m = Matcher::default();
        // Nothing typed yet: nothing found.
        assert!(m.find(&frame(&[]), &messages).is_empty());
        // "a b": both pages begin so: blanks over it until it is clear.
        let f = m.find(&frame(&[(2, 1, vec![a, b])]), &messages);
        assert_eq!(f.len(), 1);
        assert!(f[0].ambiguous);
        // "a b c": the first, 3 of 4 shown, at the cell of its first tile.
        let f = m.find(&frame(&[(2, 1, vec![a, b, c])]), &messages);
        assert_eq!(
            f,
            vec![Found {
                message: 0,
                origin: (16, 8),
                shown: 3,
                total: 4,
                ambiguous: false
            }]
        );
        // The next page typed at the same place: "a" alone is the page after the one before.
        let f = m.find(&frame(&[(2, 1, vec![a])]), &messages);
        assert_eq!((f[0].message, f[0].ambiguous), (1, false));
        // A tile that is not the message's next: not that message.
        // (The c then begins the third.)
        let f = m.find(&frame(&[(2, 1, vec![a, c])]), &messages);
        assert!(f.iter().all(|f| f.message == 2), "{f:?}");
        // A blank inside a message may be anything.
        let f = m.find(&frame(&[(0, 4, vec![c, a, d])]), &messages);
        assert_eq!((f[0].message, f[0].shown, f[0].total), (2, 2, 2));
    }

    #[test]
    fn a_shorter_message_inside_a_longer_one_gives_way() {
        let (a, b, c) = (Some(tile(1)), Some(tile(2)), Some(tile(3)));
        let messages = vec![
            message("long", &[vec![c, c], vec![a, b]]),
            message("short", &[vec![a]]),
        ];
        let mut m = Matcher::default();
        let f = m.find(&frame(&[(1, 1, vec![c, c]), (1, 2, vec![a, b])]), &messages);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].message, 0);
    }

    #[test]
    fn a_whole_message_must_show_whole() {
        let (a, b) = (Some(tile(1)), Some(tile(2)));
        let mut msg = message("picture", &[vec![a, b]]);
        msg.typed = false;
        let messages = vec![msg];
        let mut m = Matcher::default();
        assert!(m.find(&frame(&[(1, 1, vec![a])]), &messages).is_empty());
        assert_eq!(m.find(&frame(&[(1, 1, vec![a, b])]), &messages).len(), 1);
    }

    /// Every character 4 pixels on, its ink 3 wide and the capital height tall.
    struct Fixed;
    impl Measure for Fixed {
        fn scale_for_cap(&self, cap: f32) -> f32 {
            cap
        }
        fn glyph(&self, ch: char, scale: (f32, f32)) -> (f32, Option<[f32; 4]>) {
            let ink = (ch != ' ').then_some([0.0, -scale.1, 3.0 * scale.0 / CAP, 0.0]);
            (4.0 * scale.0 / CAP, ink)
        }
    }

    #[test]
    fn rows_wrap_and_shrink_and_type_out() {
        // 8 characters a line of 32 pixels.
        let set = |text: &str, n: usize, rows: i32| set_rows(text, n, [0, 0, 32, rows * 8], &Fixed);
        let p = set("aaaa bbbb cc", 99, 2);
        // Two lines: "aaaa" (wrapped before "bbbb" would pass 32), "bbbb cc".
        let tops: Vec<f32> = p.iter().map(|(_, b)| b[1]).collect();
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert_eq!(tops.iter().filter(|&&t| near(t, BASE - CAP)).count(), 4);
        assert_eq!(
            tops.iter().filter(|&&t| near(t, 8.0 + BASE - CAP)).count(),
            6
        );
        // The first 6 characters (the break counts as one).
        assert_eq!(set("aaaa bbbb cc", 6, 2).len(), 5);
        // Three lines into one row: smaller.
        let p = set("aaaa bbbb cccc", 99, 1);
        assert_eq!(p.len(), 12);
        assert!(p.iter().all(|(_, b)| b[3] <= 8.5), "{p:?}");
        // A word wider than the line is broken.
        assert_eq!(wrap("abcdefghijk", 32.0, (CAP, CAP), &Fixed).len(), 2);
    }

    #[test]
    fn a_line_narrows_to_its_room() {
        // 18 characters, about 111 pixels at full width, into 60.
        let p = set_line(
            "aaaaaaaaaaaaaaaaaa",
            99,
            [10.0, 2.0, 30.0, 12.0],
            70.0,
            &Fixed,
        );
        assert_eq!(p.len(), 18);
        let right = p.iter().map(|(_, b)| b[2]).fold(0.0, f32::max);
        assert!(right <= 70.0 + 0.01, "{right}");
        assert!(p
            .iter()
            .all(|(_, b)| (b[1] - 2.0).abs() < 0.01 && (b[3] - 12.0).abs() < 0.01));
    }

    #[test]
    fn found_text_is_drawn_over_its_area() {
        let (a, b) = (Some(tile(1)), Some(tile(2)));
        let mut msg = message("m", &[vec![a, b]]);
        msg.area = [0, 0, 4, 1];
        let messages = vec![msg];
        let f = frame(&[(2, 2, vec![a, b])]);
        let mut m = Matcher::default();
        let found = m.find(&f, &messages);
        let t = Translation::parse("m = xy z\n").unwrap();
        let drawn = draw(&f, &found, &messages, &t, &Fixed);
        // The area's four tiles, the original's two among them.
        assert_eq!(drawn.len(), 4);
        let first = drawn.iter().find(|(p, _)| p.0 == 16).unwrap().1;
        assert_eq!(first.background, 0);
        assert_eq!(first.ink, 0xffffff);
        assert!(first.translated);
        let chars: usize = drawn.values().map(|t| t.pieces.len()).sum();
        assert!(chars >= 3);
        // Without a translation nothing is drawn.
        let none = Translation::default();
        assert!(draw(&f, &found, &messages, &none, &Fixed).is_empty());
    }

    #[test]
    fn blank_tiles_are_known() {
        assert!(is_blank(&[0xff; 16]));
        assert!(is_blank(&BLANK));
        assert!(!is_blank(&tile(1)));
    }
}
