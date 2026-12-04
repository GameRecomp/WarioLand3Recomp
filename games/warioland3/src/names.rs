// SPDX-License-Identifier: MIT
//! The levels' names as the map shows them, read from the player's cartridge (none are in the
//! project): the map's name pictures in bank 37 (docs/RESEARCH.md, "The map's level names") read
//! with the outline font's table of their letters (`rc_platform::text`). Each picture names its
//! level by its own code ("N1" … "E7"), so no table of the pictures' order is needed.

use rc_platform::text::{find, LineTable, GAME_LINES};
use rc_runtime::hw::tiles::{pack, TileFrame, TileKey};

/// Where the pictures are: bank 37, 0x200 bytes each (2 rows of 16 tiles), 32 places.
const BANK_START: usize = 37 * 0x4000;
const PICTURE: usize = 0x200;
const PICTURES: usize = 32;

/// The codes in the game's order of levels (1–25).
const CODES: [&str; 25] = [
    "N1", "N2", "N3", "N4", "N5", "N6", "W1", "W2", "W3", "W4", "W5", "W6", "S1", "S2", "S3", "S4",
    "S5", "S6", "E1", "E2", "E3", "E4", "E5", "E6", "E7",
];

/// Pixels between two pieces of a picture that make a space between words.
const WORD_GAP: f32 = 3.0;
/// The code stands left of this column, the name right of it.
const NAME_FROM: f32 = 16.0;

/// The 25 levels' names (empty where a picture is not read), in the game's order.
pub fn level_names(rom: &[u8]) -> Vec<String> {
    let mut names = vec![String::new(); CODES.len()];
    let table = LineTable::parse(GAME_LINES);
    for i in 0..PICTURES {
        let Some(bytes) = rom.get(BANK_START + i * PICTURE..BANK_START + (i + 1) * PICTURE) else {
            break;
        };
        let (code, name) = read_picture(bytes, &table);
        if let Some(n) = CODES.iter().position(|&c| c == code) {
            names[n] = name;
        }
    }
    names
}

/// The name pictures by what they name: a level's code, or `temple` (the first picture, the
/// temple's, has no code); each with its 32 tiles (2 rows of 16, 16 bytes each).
pub fn pictures(rom: &[u8]) -> Vec<(String, &[u8])> {
    let table = LineTable::parse(GAME_LINES);
    let mut out = Vec::new();
    for i in 0..PICTURES {
        let Some(bytes) = rom.get(BANK_START + i * PICTURE..BANK_START + (i + 1) * PICTURE) else {
            break;
        };
        let (code, name) = read_picture(bytes, &table);
        if CODES.contains(&code.as_str()) {
            out.push((code, bytes));
        } else if i == 0 && code.is_empty() && !name.is_empty() {
            out.push(("temple".to_string(), bytes));
        }
    }
    out
}

/// The levels' codes in the game's order (1–25).
pub fn codes() -> &'static [&'static str] {
    &CODES
}

/// A picture's code and name.
fn read_picture(bytes: &[u8], table: &LineTable) -> (String, String) {
    let mut frame = TileFrame::new(128, 16);
    frame.clear();
    for t in 0..32 {
        let mut data = [0u8; 16];
        data.copy_from_slice(&bytes[t * 16..t * 16 + 16]);
        // The pictures draw their letters in colour 3 on colour 1.
        let id = frame.id(TileKey {
            data,
            colors: [0x00ff_ffff, 0x00ff_ffff, 0x0080_8080, 0],
            transparent: false,
        });
        let (tx, ty) = (t % 16, t / 16);
        for y in 0..8 {
            for x in 0..8 {
                frame.bg[(ty * 8 + y) * 128 + tx * 8 + x] = pack(id, x as u8, y as u8);
            }
        }
    }
    // Every piece once (one reaching across tiles is in each), left to right.
    let mut pieces: Vec<(f32, f32, String)> = Vec::new();
    for (p, t) in find(&frame, table) {
        for (s, b) in t.pieces {
            let (x0, x1) = (p.0 as f32 + b[0], p.0 as f32 + b[2]);
            if !pieces.iter().any(|q| (q.0 - x0).abs() < 0.5) {
                pieces.push((x0, x1, s));
            }
        }
    }
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut code, mut name) = (String::new(), String::new());
    let mut end = f32::NEG_INFINITY;
    for (x0, x1, s) in pieces {
        if x0 < NAME_FROM {
            code.push_str(&s);
            continue;
        }
        if !name.is_empty() && x0 - end >= WORD_GAP {
            name.push(' ');
        }
        name.push_str(&s);
        end = x1;
    }
    (code, name)
}
