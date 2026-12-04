// SPDX-License-Identifier: MIT
//! The game's text as messages for translations (`rc_platform::captions`, docs/PLAN.md M6e),
//! read from the player's cartridge at the start and kept in memory only: none of the game's
//! text is in the project. The translations come from a [`Source`]: for now text files outside
//! the repository (`lang/<code>.txt` in the user directory, or `RC_LANG_DIR`).
//!
//! The game has no message engine: each text is a screen layout (tile numbers, a row after
//! another) packed by the run-length coding the game unpacks everywhere (docs/RESEARCH.md, "The
//! game's text"). The talks are 16 columns wide in pages of 4 rows (up to 3 rows of text, page 0
//! the speaker); the temple's hint has the speaker, a line before the level's name and the 28
//! places of the names, 2 rows each, in the map's order (N, W, S, E, 7 each). The tiles' shapes
//! come from the text font's tiles in the cartridge. The map's name pictures are messages too.
//!
//! Ids: `bb:aaaa#n`, the layout's bank and address and the page (talks) or the first row (the
//! boxes); a level's code (`N1` … `E7`) or `temple` for the levels' names, on the map and in the
//! temple's hint alike.

use rc_platform::captions::{is_blank, shape, Captions, Message, Style, Translation};
use std::path::PathBuf;

/// The languages there may be translations for (ISO 639-1 codes).
pub const LANGUAGES: [&str; 4] = ["de", "es", "it", "fr"];

/// Where translations come from. Files for now; a later source may make them from the
/// cartridge (the id's place and its text are all a translation is keyed by).
pub trait Source {
    /// The translation into `code` (one of [`LANGUAGES`]), if there is one.
    fn translation(&self, code: &str) -> Option<Translation>;
}

/// Translation files in a folder, `<code>.txt` each (UTF-8, `id = text` lines).
pub struct Dir(pub PathBuf);

impl Source for Dir {
    fn translation(&self, code: &str) -> Option<Translation> {
        let path = self.0.join(format!("{code}.txt"));
        let text = std::fs::read_to_string(&path).ok()?;
        match Translation::parse(&text) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("warioland3: {}: {e}", path.display());
                None
            }
        }
    }
}

/// The folder translation files are read from: `RC_LANG_DIR`, else `lang/` in the user
/// directory.
pub fn lang_dir() -> PathBuf {
    std::env::var_os("RC_LANG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| rc_platform::user_dir().join("lang"))
}

/// The cartridge's messages and the translations the source has.
pub fn captions(rom: &[u8], source: &dyn Source) -> Captions {
    let languages = LANGUAGES
        .iter()
        .filter_map(|&c| source.translation(c).map(|t| (c.to_string(), t)))
        .collect();
    Captions {
        messages: messages(rom),
        languages,
    }
}

/// A run-length layout: a count byte, 0 ending it; with bit 7 set, that many (bits 0–6) bytes
/// follow as they are, else the next byte is repeated that many times.
fn unpack(rom: &[u8], bank: usize, addr: usize, limit: usize) -> Option<Vec<u8>> {
    let mut i = offset(bank, addr);
    let mut out = Vec::new();
    loop {
        let n = usize::from(*rom.get(i)?);
        i += 1;
        if n == 0 {
            return Some(out);
        }
        if n & 0x80 != 0 {
            out.extend_from_slice(rom.get(i..i + (n & 0x7f))?);
            i += n & 0x7f;
        } else {
            out.extend(std::iter::repeat_n(*rom.get(i)?, n));
            i += 1;
        }
        if out.len() > limit {
            return None;
        }
    }
}

/// A banked address's place in the cartridge.
fn offset(bank: usize, addr: usize) -> usize {
    if bank == 0 {
        addr
    } else {
        bank * 0x4000 + addr - 0x4000
    }
}

/// The text font's tiles: unpacked to VRAM 0x8000 (the tiles 0x000–0x17f), drawn by tile
/// number with 0x8800 addressing (numbers below 0x80 at 0x100 on).
const FONT: (usize, usize) = (0x7c, 0x5d5d);

/// The text font: each tile number's 16 bytes.
struct Font(Vec<u8>);

impl Font {
    fn read(rom: &[u8]) -> Option<Font> {
        let data = unpack(rom, FONT.0, FONT.1, 0x3000)?;
        (data.len() >= 0x180 * 16).then_some(Font(data))
    }

    /// The shape tile number `n` shows, none where blank.
    fn cell(&self, n: u8) -> Option<u64> {
        let t = if n < 0x80 {
            0x100 + usize::from(n)
        } else {
            usize::from(n)
        };
        let d: [u8; 16] = self.0[t * 16..t * 16 + 16].try_into().ok()?;
        (!is_blank(&d)).then(|| shape(&d))
    }
}

/// Talks: 16 columns, pages of 4 rows; tile numbers that are no text.
const TALKS: [(usize, usize); 3] = [(0x2c, 0x77f9), (0x2c, 0x6424), (0x57, 0x6225)];
const TALK_BLANKS: [u8; 3] = [0x7e, 0x7f, 0x5d];
/// The temple's hint before a level: the speaker (row 0), the line before the name (row 1),
/// the names' places from row 4, 2 rows each.
const HINT: (usize, usize) = (0x2c, 0x611a);
/// Boxes of 32 columns: their texts' places (row, column, rows, columns), and the tile numbers
/// that are no text there. The time-trial box (not seen yet in a run) and the language menu.
type Boxes = (usize, usize, &'static [(u8, u8, u8, u8)], &'static [u8]);
const BOXES: [Boxes; 2] = [
    (
        0x01,
        0x73e6,
        &[(3, 3, 1, 15), (5, 3, 5, 15), (11, 3, 4, 15)],
        &[0x00, 0x01, 0x10, 0x11],
    ),
    (0x7c, 0x7650, &[(7, 5, 1, 8), (9, 5, 1, 8)], &[0x3e]),
];

/// Every message of the cartridge (empty when its font is not where this dump has it).
pub fn messages(rom: &[u8]) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    let Some(font) = Font::read(rom) else {
        return out;
    };
    let cells = |rows: &[&[u8]], blanks: &[u8]| -> Vec<Vec<Option<u64>>> {
        rows.iter()
            .map(|r| {
                r.iter()
                    .map(|&n| (!blanks.contains(&n)).then(|| font.cell(n)).flatten())
                    .collect()
            })
            .collect()
    };
    let mut add = |m: Message| {
        // Rows without text at the end are none of the message's; a message the same as one
        // before (the speaker of every talk) is that one.
        let mut m = m;
        while m
            .cells
            .last()
            .is_some_and(|r| r.iter().all(Option::is_none))
        {
            m.cells.pop();
        }
        if !m.cells.is_empty() && !out.iter().any(|o| o.cells == m.cells) {
            out.push(m);
        }
    };
    for (bank, addr) in TALKS {
        let Some(data) = unpack(rom, bank, addr, 0x1000) else {
            continue;
        };
        for (page, rows) in data.chunks(64).enumerate() {
            let rows: Vec<&[u8]> = rows.chunks(16).collect();
            add(Message {
                id: format!("{bank:02x}:{addr:04x}#{page}"),
                cells: cells(&rows, &TALK_BLANKS),
                area: [0, 0, 16, if page == 0 { 1 } else { 3 }],
                style: Style::Rows,
                typed: true,
            });
        }
    }
    if let Some(data) = unpack(rom, HINT.0, HINT.1, 0x1000) {
        let rows: Vec<&[u8]> = data.chunks(16).collect();
        for r in 0..2 {
            add(Message {
                id: format!("{:02x}:{:04x}#{r}", HINT.0, HINT.1),
                cells: cells(&rows[r..r + 1], &TALK_BLANKS),
                area: [0, 0, 16, 1],
                style: Style::Rows,
                typed: true,
            });
        }
        for place in 0..28 {
            let (region, n) = (place / 7, place % 7 + 1);
            let r = 4 + 2 * place;
            if r + 2 > rows.len() {
                break;
            }
            add(Message {
                id: format!("{}{n}", ["N", "W", "S", "E"][region]),
                cells: cells(&rows[r..r + 2], &TALK_BLANKS),
                area: [0, 0, 16, 2],
                style: Style::Rows,
                typed: true,
            });
        }
    }
    for (bank, addr, places, blanks) in BOXES {
        let Some(data) = unpack(rom, bank, addr, 0x1000) else {
            continue;
        };
        let rows: Vec<&[u8]> = data.chunks(32).collect();
        for &(r, c, h, w) in places {
            let (r, c, h, w) = (
                usize::from(r),
                usize::from(c),
                usize::from(h),
                usize::from(w),
            );
            let Some(part) = rows.get(r..r + h) else {
                continue;
            };
            let part: Vec<&[u8]> = part.iter().map(|row| &row[c..c + w]).collect();
            add(Message {
                id: format!("{bank:02x}:{addr:04x}#{r}"),
                cells: cells(&part, blanks),
                area: [0, 0, w as u8, h as u8],
                style: Style::Rows,
                typed: true,
            });
        }
    }
    // The map's name pictures: the name right of the code, one line over both rows.
    for (code, bytes) in crate::names::pictures(rom) {
        let cells = (0..2)
            .map(|row| {
                (0..16)
                    .map(|col| {
                        let t = (row * 16 + col) * 16;
                        let d: [u8; 16] = bytes[t..t + 16].try_into().expect("16 bytes");
                        (!is_blank(&d)).then(|| shape(&d))
                    })
                    .collect()
            })
            .collect();
        add(Message {
            id: code,
            cells,
            area: [2, 0, 14, 2],
            style: Style::Line,
            typed: false,
        });
    }
    out
}

/// Whether an id is one the messages may have (the form only): `bb:aaaa#n`, a level's code or
/// `temple`.
pub fn is_id(id: &str) -> bool {
    if id == "temple" || crate::names::codes().contains(&id) {
        return true;
    }
    let Some((place, n)) = id.split_once('#') else {
        return false;
    };
    let Some((bank, addr)) = place.split_once(':') else {
        return false;
    };
    bank.len() == 2
        && addr.len() == 4
        && u8::from_str_radix(bank, 16).is_ok()
        && u16::from_str_radix(addr, 16).is_ok()
        && n.parse::<u8>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_length_layouts_unpack() {
        // At 01:4000: 3 × 0x7e, then 2 bytes as they are, then the end.
        let mut rom = vec![0u8; 0x8000];
        rom[0x4000..0x4006].copy_from_slice(&[3, 0x7e, 0x82, 1, 2, 0]);
        assert_eq!(
            unpack(&rom, 1, 0x4000, 100),
            Some(vec![0x7e, 0x7e, 0x7e, 1, 2])
        );
        assert_eq!(unpack(&rom, 1, 0x4000, 2), None);
    }

    #[test]
    fn ids_have_their_form() {
        for id in ["2c:77f9#3", "N1", "E7", "temple", "7c:7650#9"] {
            assert!(is_id(id), "{id}");
        }
        for id in ["N8", "2c:77f9", "2c77f9#3", "zz:77f9#1", "hello"] {
            assert!(!is_id(id), "{id}");
        }
    }

    #[test]
    fn a_folder_gives_its_languages() {
        let dir = std::env::temp_dir().join(format!("wl3-lang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("de.txt"), "N1 = Erfunden\n").unwrap();
        std::fs::write(dir.join("fr.txt"), "N1\n").unwrap();
        let source = Dir(dir.clone());
        assert_eq!(
            source
                .translation("de")
                .and_then(|t| t.get("N1").map(String::from)),
            Some("Erfunden".to_string())
        );
        assert!(source.translation("fr").is_none(), "a broken file is none");
        assert!(source.translation("es").is_none());
        let c = captions(&[], &source);
        assert!(c.messages.is_empty());
        assert_eq!(c.languages.len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
