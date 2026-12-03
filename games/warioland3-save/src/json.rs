// SPDX-License-Identifier: MIT
//! The save as JSON (docs/SAVES.md, "The JSON save"): what the shell writes, readable and editable
//! by hand, made into the battery RAM when the game starts.
//!
//! Every byte the game reads has a place of its own: the progress and the game in progress by
//! name, the level as it was (Wario, the camera, each object's slot, the map) by name, the bytes
//! whose meaning is open by their address (`open`, as numbers), a value no name can hold (an odd
//! bit) in `raw`, the bytes outside the records in `other`. A save made into JSON and back
//! is the same save to the game: each record once (the first valid copy, as the game takes it),
//! written into the copies listed, every sum made again. What the original cannot keep goes into
//! `extra`, which the game never sees and the shell keeps as it finds it (with fields of its own:
//! when it wrote, how often, how long the game ran).

use crate::{from_bcd, to_bcd, Error, Kind, Mem, Save, AREAS, COLOURS, COPIES, LEVELS, SIZE};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The `format` of a file.
pub const FORMAT: &str = "Wario Land 3 save";
/// The `version` this writes and reads (no other).
pub const VERSION: u32 = 2;

/// Blocks in a row of the level's map (one byte a block).
const ROW: usize = 256;
/// The level's map and the backup a save from the pause menu makes: cartridge RAM (level areas
/// 1 and 2, as one range each).
const MAP: std::ops::Range<usize> = 0x2000..0x5000;
const MAP_BACKUP: std::ops::Range<usize> = 0x5000..0x8000;
/// The game's state in the game record: 0xCA5C–0xCAC9.
const STATE: std::ops::Range<u8> = 0x5c..0xca;
/// Bank 1's part of the game record: 0xD000–0xD149 (eight object slots, the running one, more).
const BANK1: u16 = 0x14a;
const SLOT: usize = 32;
/// Bytes the game writes outside every record (one a level?), when not all 0xFF.
const OPEN_0FE0: std::ops::Range<usize> = 0x0fe0..0x0ff9;

/// A whole save.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct File {
    pub format: String,
    pub version: u32,
    /// The progress record (`war3`); none before the first save.
    pub progress: Option<Record>,
    /// The game in progress (`WAR3`, "save" in the pause menu), with `in_level`.
    pub game: Option<Record>,
    /// 0x0FE0–0x0FF8: written by the game outside every record (open; one a level?), when not
    /// all 0xFF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_0fe0: Option<Vec<u8>>,
    /// Other bytes of the battery RAM outside the records, their sums and the level areas that
    /// are not 0xFF, by offset (hexadecimal): none in the saves seen so far.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub other: BTreeMap<String, String>,
    /// More than the original keeps; the game never sees it.
    #[serde(default)]
    pub extra: Extra,
}

/// What the original save cannot hold. Fields not named here stay as they are.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
pub struct Extra {
    /// The program that wrote the file last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// When it wrote it (UTC, ISO 8601).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
    /// How often the game saved into this file.
    #[serde(default)]
    pub writes: u64,
    /// How long the game ran with this file, in seconds (paused or not).
    #[serde(default)]
    pub play_seconds: u64,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

/// One record: the progress by name (both kinds hold it), and for the game in progress the
/// level as it was.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Record {
    /// The copies that hold it: A and B (progress), A to D (game; continuing clears A and B).
    pub copies: Vec<String>,
    /// How often the game saved (0xCA00–0xCA03).
    pub saves: u32,
    /// 0–999.
    pub coins: u16,
    /// The level times 8 and a part (0xCA06).
    pub stage: u8,
    /// Each level's best time, "M:SS", or null.
    pub best_times: Vec<Option<String>>,
    /// The treasures the game counted (it counts them again from `treasures`).
    pub treasure_count: u16,
    /// Night (0xCA3B bit 4).
    pub night: bool,
    /// The time of day turns at the next return to the map (bit 7).
    pub night_switch_due: bool,
    /// The map's copy of the time of day (bit 0).
    pub map_night: bool,
    /// An event after a special treasure (0xCA3C; open in detail).
    pub event: u8,
    /// The game is beaten (the title offers the time attack).
    pub game_beaten: bool,
    /// The levels whose eight musical coins are all found.
    pub music_coins: Vec<u8>,
    /// The four golf courses' best results, or null.
    pub golf: Vec<Option<u8>>,
    /// English (else Japanese).
    pub english: bool,
    /// The treasures found, 1–100.
    pub treasures: Vec<u8>,
    /// The level Wario is in or was last in, 1–25.
    pub level: u8,
    /// 0xCA47–0xCA5A (open: zero in every save so far).
    pub open_ca47: Vec<u8>,
    /// Bank 2's 0xD00D, 0xD00E and 0xD010 (open: 0xFF, 0x1B and 0 so far).
    pub open_d00d: u8,
    pub open_d00e: u8,
    pub open_d010: u8,
    /// The game in progress only: the level as it was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_level: Option<InLevel>,
    /// Values the names above cannot hold (a digit where the game keeps none, a bit it never
    /// sets), by the game's address (`CA04`, `2:D000`, `1:D010`): hexadecimal from there on,
    /// written last.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw: BTreeMap<String, String>,
}

/// The level of a game in progress.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct InLevel {
    /// The level's chests opened: grey, red, green, blue (0xCA5B bits 4–7).
    pub chests_opened: Vec<String>,
    /// Wario's place in the level, world pixels (y 0xCA61–0xCA62, x 0xCA63–0xCA64).
    pub wario: Place,
    /// The screen's top left in the level, world pixels (y 0xCAC4–0xCAC5, x 0xCAC6–0xCAC7).
    pub camera: Place,
    /// The objects' eight slots (bank 1's 0xD000–0xD0FF), null where a slot is all zero.
    pub objects: Vec<Option<Object>>,
    /// The copy of the slot that was running (bank 1's 0xD100–0xD11F).
    pub running: Option<Object>,
    /// The bytes of the level's state whose meaning is open (the rest of 0xCA5C–0xCAC9, bank 1's
    /// 0xD120–0xD149), by the address of each run (`CA5C`, `1:D120`).
    pub open: BTreeMap<String, Vec<u8>>,
    /// The level's map: a block a byte, 256 blocks a row (level area 1, cartridge RAM
    /// 0x2000–0x4FFF), hexadecimal, a row a line.
    pub map: Vec<String>,
    /// The copy of the map a save from the pause menu leaves (level area 2, 0x5000–0x7FFF).
    pub map_backup: Vec<String>,
}

/// A place in the level, world pixels.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub y: u16,
    pub x: u16,
}

/// An object's slot (docs/RESEARCH.md, "The object table").
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Object {
    /// Flag bit 0: the slot is in use.
    pub in_use: bool,
    /// Bit 1: drawn (within 24 pixels of the screen and not hidden).
    pub drawn: bool,
    /// Bit 4: not drawn.
    pub hidden: bool,
    /// Bit 7: drawn in front of the other objects.
    pub front: bool,
    /// The flags' other bits (2, 3, 5, 6; open).
    pub flags_other: u8,
    /// The world position (bytes 3–6, low byte first).
    pub y: u16,
    pub x: u16,
    /// Byte 7's high nibble: its code is in bank 0x10 plus it, its frames in bank 0x60 plus it
    /// (the lower three bits).
    pub bank: u8,
    /// Its place on the screen as OAM holds it (bytes 0x0D, 0x0E: y + 16 and x + 8, 8 bits).
    pub oam_y: u8,
    pub oam_x: u8,
    /// The frame shown (byte 0x0F) and the frame table (0x10–0x11, in its frames' bank).
    pub frame: u8,
    pub frame_table: u16,
    /// Its code (bytes 0x1E–0x1F, in its code's bank).
    pub code: u16,
    /// The bytes whose meaning is open, by offset in the slot (hexadecimal; byte 7's low
    /// nibble as "07").
    pub open: BTreeMap<String, Vec<u8>>,
}

/// The slot's bytes no name holds: 1–2, 8–0x0C, 0x12–0x1D.
const OBJECT_OPEN: [std::ops::Range<usize>; 3] = [1..3, 8..0x0d, 0x12..0x1e];

impl Object {
    fn from_bytes(o: &[u8]) -> Option<Object> {
        if o.iter().all(|&b| b == 0) {
            return None;
        }
        let word = |i: usize| u16::from(o[i]) | u16::from(o[i + 1]) << 8;
        let mut open = BTreeMap::new();
        if o[7] & 0x0f != 0 {
            open.insert("07".to_string(), vec![o[7] & 0x0f]);
        }
        for r in OBJECT_OPEN {
            if o[r.clone()].iter().any(|&b| b != 0) {
                open.insert(format!("{:02X}", r.start), o[r].to_vec());
            }
        }
        Some(Object {
            in_use: o[0] & 1 != 0,
            drawn: o[0] & 2 != 0,
            hidden: o[0] & 0x10 != 0,
            front: o[0] & 0x80 != 0,
            flags_other: o[0] & 0x6c,
            y: word(3),
            x: word(5),
            bank: o[7] >> 4,
            oam_y: o[0x0d],
            oam_x: o[0x0e],
            frame: o[0x0f],
            frame_table: word(0x10),
            code: word(0x1e),
            open,
        })
    }

    fn to_bytes(&self, what: &str) -> Result<[u8; SLOT], Error> {
        let mut o = [0u8; SLOT];
        if self.flags_other & !0x6c != 0 {
            return Err(value(format!(
                "{what}: flags_other {:#04x}: only bits 2, 3, 5 and 6",
                self.flags_other
            )));
        }
        if self.bank > 15 {
            return Err(value(format!("{what}: bank {}: at most 15", self.bank)));
        }
        o[0] = u8::from(self.in_use)
            | u8::from(self.drawn) << 1
            | u8::from(self.hidden) << 4
            | u8::from(self.front) << 7
            | self.flags_other;
        let mut word = |i: usize, v: u16| o[i..i + 2].copy_from_slice(&v.to_le_bytes());
        word(3, self.y);
        word(5, self.x);
        word(0x10, self.frame_table);
        word(0x1e, self.code);
        o[7] = self.bank << 4;
        o[0x0d] = self.oam_y;
        o[0x0e] = self.oam_x;
        o[0x0f] = self.frame;
        for (at, bytes) in &self.open {
            let i = usize::from_str_radix(at, 16)
                .map_err(|_| value(format!("{what}: open: \"{at}\" is no offset")))?;
            if i == 7 && bytes.len() == 1 && bytes[0] < 16 {
                o[7] |= bytes[0];
                continue;
            }
            let fits = OBJECT_OPEN
                .iter()
                .any(|r| r.start <= i && i + bytes.len() <= r.end);
            if !fits {
                return Err(value(format!(
                    "{what}: open: {at} and {} bytes: not a place without a name",
                    bytes.len()
                )));
            }
            o[i..i + bytes.len()].copy_from_slice(bytes);
        }
        Ok(o)
    }
}

/// The game record's state bytes (offset from 0xCA00, value) and bank 1's part.
type LevelBytes = (Vec<(u8, u8)>, Vec<u8>);

/// Where the level's state has names: Wario 0xCA61–0xCA64, the camera 0xCAC4–0xCAC7.
fn state_named(o: u8) -> bool {
    (0x61..0x65).contains(&o) || (0xc4..0xc8).contains(&o)
}

impl InLevel {
    /// From the game record's state (0xCA5B–0xCAC9), bank 1's part and the battery RAM.
    fn from_bytes(ca: impl Fn(u8) -> u8, bank1: &[u8], sram: &[u8]) -> InLevel {
        let place = |o: u8| Place {
            y: u16::from_be_bytes([ca(o), ca(o + 1)]),
            x: u16::from_be_bytes([ca(o + 2), ca(o + 3)]),
        };
        let mut open = BTreeMap::new();
        let mut run: Option<(u8, Vec<u8>)> = None;
        for o in STATE {
            if state_named(o) {
                if let Some((at, v)) = run.take() {
                    open.insert(crate::Mem::Ca(at).address(), v);
                }
                continue;
            }
            run.get_or_insert((o, Vec::new())).1.push(ca(o));
        }
        if let Some((at, v)) = run {
            open.insert(crate::Mem::Ca(at).address(), v);
        }
        open.insert(Mem::Bank1(0x120).address(), bank1[0x120..].to_vec());
        let rows = |r: std::ops::Range<usize>| sram[r].chunks(ROW).map(hex).collect();
        InLevel {
            chests_opened: (0..4)
                .filter(|k| ca(0x5b) & (0x10 << k) != 0)
                .map(|k| COLOURS[k].to_string())
                .collect(),
            wario: place(0x61),
            camera: place(0xc4),
            objects: bank1[..0x100]
                .chunks(SLOT)
                .map(Object::from_bytes)
                .collect(),
            running: Object::from_bytes(&bank1[0x100..0x120]),
            open,
            map: rows(MAP),
            map_backup: rows(MAP_BACKUP),
        }
    }

    /// The state (0xCA5B..0xCAC9, by offset from 0xCA00) and bank 1's part.
    fn to_bytes(&self) -> Result<LevelBytes, Error> {
        let mut ca = Vec::new();
        let mut chests = 0;
        for c in &self.chests_opened {
            let k = COLOURS
                .iter()
                .position(|x| x.eq_ignore_ascii_case(c))
                .ok_or_else(|| value(format!("chests_opened: \"{c}\": grey, red, green, blue")))?;
            chests |= 0x10 << k;
        }
        ca.push((0x5b, chests));
        for (o, p) in [(0x61u8, self.wario), (0xc4, self.camera)] {
            let [y0, y1] = p.y.to_be_bytes();
            let [x0, x1] = p.x.to_be_bytes();
            ca.extend([(o, y0), (o + 1, y1), (o + 2, x0), (o + 3, x1)]);
        }
        let mut bank1 = vec![0u8; usize::from(BANK1)];
        if self.objects.len() != 8 {
            return Err(value("objects: eight slots".into()));
        }
        for (i, o) in self.objects.iter().enumerate() {
            if let Some(o) = o {
                let b = o.to_bytes(&format!("objects[{i}]"))?;
                bank1[i * SLOT..][..SLOT].copy_from_slice(&b);
            }
        }
        if let Some(o) = &self.running {
            bank1[0x100..0x120].copy_from_slice(&o.to_bytes("running")?);
        }
        for (at, bytes) in &self.open {
            let start =
                Mem::parse(at).ok_or_else(|| value(format!("open: \"{at}\" is no address")))?;
            for (i, &b) in bytes.iter().enumerate() {
                let m = next(start, i)
                    .ok_or_else(|| value(format!("open: {at} runs past its part of WRAM")))?;
                match m {
                    Mem::Ca(o) if STATE.contains(&o) && !state_named(o) => ca.push((o, b)),
                    Mem::Bank1(o) if (0x120..BANK1).contains(&o) => bank1[usize::from(o)] = b,
                    _ => {
                        return Err(value(format!(
                            "open: {}: not a place without a name",
                            m.address()
                        )))
                    }
                }
            }
        }
        Ok((ca, bank1))
    }

    /// The map and its backup into the battery RAM.
    fn write_maps(&self, sram: &mut [u8]) -> Result<(), Error> {
        for (name, rows, r) in [
            ("map", &self.map, MAP),
            ("map_backup", &self.map_backup, MAP_BACKUP),
        ] {
            let data = unhex(&rows.concat(), name)?;
            if data.len() != r.len() {
                return Err(value(format!(
                    "{name}: {} bytes, not {}",
                    data.len(),
                    r.len()
                )));
            }
            sram[r].copy_from_slice(&data);
        }
        Ok(())
    }
}

/// The save as JSON, with `extra` (pretty printed).
pub fn to_json(save: &Save, extra: &Extra) -> String {
    let mut f = File::from_save(save);
    f.extra = extra.clone();
    let mut s = compact(&serde_json::to_string_pretty(&f).expect("a save always serialises"));
    s.push('\n');
    s
}

/// Lines no longer than this where arrays of plain values are filled.
const WIDTH: usize = 100;

/// Arrays of plain values (numbers, strings, null) filled into lines rather than one a line;
/// on the opening line when they fit.
fn compact(pretty: &str) -> String {
    let lines: Vec<&str> = pretty.lines().collect();
    let indent = |t: &str| t.len() - t.trim_start().len();
    let mut out = String::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if l.ends_with('[') {
            let mut j = i + 1;
            let mut plain = true;
            while j < lines.len()
                && !(indent(lines[j]) == indent(l) && lines[j].trim_start().starts_with(']'))
            {
                plain &= !lines[j].ends_with('{') && !lines[j].ends_with('[');
                j += 1;
            }
            if plain && j < lines.len() {
                let items: Vec<&str> = lines[i + 1..j].iter().map(|t| t.trim()).collect();
                let one = items.join(" ");
                let close = lines[j].trim();
                if l.len() + one.len() + close.len() <= WIDTH {
                    out += &format!("{l}{one}{close}\n");
                } else {
                    out += l;
                    out += "\n";
                    let pad = " ".repeat(indent(l) + 2);
                    let mut line = String::new();
                    for item in items {
                        if !line.is_empty() && pad.len() + line.len() + 1 + item.len() > WIDTH {
                            out += &format!("{pad}{line}\n");
                            line.clear();
                        }
                        if !line.is_empty() {
                            line.push(' ');
                        }
                        line += item;
                    }
                    out += &format!("{pad}{line}\n{}\n", lines[j]);
                }
                i = j + 1;
                continue;
            }
        }
        out += l;
        out += "\n";
        i += 1;
    }
    out.pop();
    out
}

/// The save and its `extra` from JSON.
pub fn from_json(text: &str) -> Result<(Save, Extra), Error> {
    let json = |e: serde_json::Error| Error::Value(format!("JSON: {e}"));
    // The version first, so that another one is named rather than its fields.
    let v: Value = serde_json::from_str(text).map_err(json)?;
    match v.get("version").and_then(Value::as_u64) {
        Some(n) if n != u64::from(VERSION) => {
            return Err(Error::Value(format!(
                "version {n}: this program reads version {VERSION} only"
            )))
        }
        _ => {}
    }
    let f: File = serde_json::from_value(v).map_err(json)?;
    let save = f.to_save()?;
    Ok((save, f.extra))
}

/// Whether bytes look like the JSON save rather than the battery RAM.
pub fn is_json(bytes: &[u8]) -> bool {
    bytes.len() != SIZE && bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
}

impl File {
    /// The save as the game would take it.
    pub fn from_save(s: &Save) -> File {
        let states = s.copies();
        let record = |kind: Kind| -> Option<Record> {
            let valid: Vec<_> = states
                .iter()
                .filter(|c| c.copy.kind == kind && c.valid())
                .collect();
            let first = valid.first()?;
            let bytes = &s.bytes[first.copy.at..first.copy.at + kind.size()];
            let mut copies: Vec<String> =
                valid.iter().map(|c| letter(c.copy.name).into()).collect();
            copies.sort();
            let sram = (kind == Kind::Game).then_some(&s.bytes[..]);
            Some(decode(bytes, kind, copies, sram))
        };
        let mut other = BTreeMap::new();
        let mut known = known_ranges();
        known.push(OPEN_0FE0);
        let open_0fe0 = s.bytes[OPEN_0FE0]
            .iter()
            .any(|&b| b != 0xff)
            .then(|| s.bytes[OPEN_0FE0].to_vec());
        let mut i = 0;
        while i < SIZE {
            if known.iter().any(|r| r.contains(&i)) || s.bytes[i] == 0xff {
                i += 1;
                continue;
            }
            let start = i;
            while i < SIZE && !known.iter().any(|r| r.contains(&i)) && s.bytes[i] != 0xff {
                i += 1;
            }
            other.insert(format!("{start:04X}"), hex(&s.bytes[start..i]));
        }
        File {
            format: FORMAT.into(),
            version: VERSION,
            progress: record(Kind::Progress),
            game: record(Kind::Game),
            open_0fe0,
            other,
            extra: Extra::default(),
        }
    }

    /// The battery RAM: every record in the copies it lists, the sums made again.
    pub fn to_save(&self) -> Result<Save, Error> {
        if self.format != FORMAT {
            return Err(Error::Value(format!(
                "format \"{}\": not \"{FORMAT}\"",
                self.format
            )));
        }
        if self.version != VERSION {
            return Err(Error::Value(format!(
                "version {}: this program reads version {VERSION} only",
                self.version
            )));
        }
        // As the game leaves the battery RAM before its first save.
        let mut s = Save {
            bytes: vec![0xff; SIZE],
        };
        for c in COPIES {
            s.bytes[c.at..c.at + 4].fill(0);
        }
        for (at, h) in &self.other {
            let at = usize::from_str_radix(at.trim_start_matches("0x"), 16)
                .map_err(|_| Error::Value(format!("other: \"{at}\" is no offset")))?;
            let bytes = unhex(h, "other")?;
            if at + bytes.len() > SIZE {
                return Err(Error::Value(format!("other: {at:04X} runs past the end")));
            }
            s.bytes[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        if let Some(b) = &self.open_0fe0 {
            if b.len() != OPEN_0FE0.len() {
                return Err(value(format!("open_0fe0: {} bytes, not 25", b.len())));
            }
            s.bytes[OPEN_0FE0].copy_from_slice(b);
        }
        for (kind, rec) in [(Kind::Progress, &self.progress), (Kind::Game, &self.game)] {
            let Some(rec) = rec else { continue };
            let what = if kind == Kind::Game {
                "game"
            } else {
                "progress"
            };
            let ctx = |e: Error| Error::Value(format!("{what}: {e}"));
            let bytes = encode(rec, kind).map_err(ctx)?;
            if rec.copies.is_empty() {
                return Err(ctx(Error::Value("copies: at least one".into())));
            }
            for name in &rec.copies {
                let c = COPIES
                    .iter()
                    .find(|c| c.kind == kind && letter(c.name).eq_ignore_ascii_case(name))
                    .ok_or_else(|| ctx(Error::Value(format!("copies: no copy \"{name}\""))))?;
                s.bytes[c.at..c.at + kind.size()].copy_from_slice(&bytes);
            }
            if let Some(l) = &rec.in_level {
                l.write_maps(&mut s.bytes).map_err(ctx)?;
            }
        }
        s.fix();
        Ok(s)
    }
}

/// The byte ranges of the battery RAM the records, their sums and the level areas take.
fn known_ranges() -> Vec<std::ops::Range<usize>> {
    let mut v: Vec<_> = COPIES.iter().map(|c| c.at..c.at + c.kind.size()).collect();
    // Each sum base: the mark of an interrupted save and the sums up to k = 15.
    v.extend(crate::CHECK_BASES.iter().map(|&b| b..b + 17));
    v.extend(AREAS.iter().flat_map(|(_, _, r)| r.clone()));
    v
}

/// "A" of "progress A".
fn letter(name: &str) -> &str {
    name.rsplit(' ').next().unwrap_or(name)
}

/// Every byte of a record, in order.
pub fn mems(kind: Kind) -> Vec<Mem> {
    let ca = match kind {
        Kind::Progress => 0x5b,
        Kind::Game => 0xca,
    };
    let mut v: Vec<Mem> = (0..ca).map(Mem::Ca).collect();
    v.extend((0..0x11).map(Mem::Bank2));
    if kind == Kind::Game {
        v.extend((0..0x14a).map(Mem::Bank1));
    }
    v
}

/// The place after `m`, in the same part of WRAM.
fn next(m: Mem, n: usize) -> Option<Mem> {
    Some(match m {
        Mem::Ca(o) => Mem::Ca(u8::try_from(usize::from(o) + n).ok()?),
        Mem::Bank2(o) => Mem::Bank2(u8::try_from(usize::from(o) + n).ok()?),
        Mem::Bank1(o) => Mem::Bank1(u16::try_from(usize::from(o) + n).ok()?),
    })
}

fn decode(rec: &[u8], kind: Kind, copies: Vec<String>, sram: Option<&[u8]>) -> Record {
    let get = |m: Mem| rec[kind.offset(m).expect("in the record")];
    let ca = |o: u8| get(Mem::Ca(o));
    let digits = |b: u8| from_bcd(b).min(99);
    let best_times = (0..LEVELS as u8)
        .map(|l| {
            let (a, b) = (ca(0x07 + 2 * l), ca(0x08 + 2 * l));
            (a != 0xaa || b != 0xaa).then(|| format!("{}:{:02}", digits(a), digits(b).min(59)))
        })
        .collect();
    let in_level = sram.map(|sram| {
        let bank1: Vec<u8> = (0..BANK1).map(|o| get(Mem::Bank1(o))).collect();
        InLevel::from_bytes(ca, &bank1, sram)
    });
    let mut r = Record {
        copies,
        saves: u32::from_be_bytes([ca(0), ca(1), ca(2), ca(3)]),
        coins: u16::from(ca(0x04) & 0x0f) * 100 + u16::from(digits(ca(0x05))),
        stage: ca(0x06),
        best_times,
        treasure_count: u16::from(ca(0x39)) * 100 + u16::from(digits(ca(0x3a))),
        night: ca(0x3b) & 0x10 != 0,
        night_switch_due: ca(0x3b) & 0x80 != 0,
        map_night: ca(0x3b) & 1 != 0,
        event: ca(0x3c),
        game_beaten: ca(0x3d) & 2 != 0,
        music_coins: (1..=LEVELS as u8)
            .filter(|l| {
                let i = l - 1;
                ca(0x3e + i / 8) & (1 << (i % 8)) != 0
            })
            .collect(),
        golf: (0..4)
            .map(|c| Some(ca(0x42 + c)).filter(|&v| v != 0xaa))
            .collect(),
        english: ca(0x46) != 0,
        treasures: (1..=crate::TREASURES as u8)
            .filter(|&n| get(Mem::Bank2(n / 8)) & (1 << (n % 8)) != 0)
            .collect(),
        level: get(Mem::Bank2(0x0f)),
        open_ca47: (0x47..0x5b).map(ca).collect(),
        open_d00d: get(Mem::Bank2(0x0d)),
        open_d00e: get(Mem::Bank2(0x0e)),
        open_d010: get(Mem::Bank2(0x10)),
        in_level,
        raw: BTreeMap::new(),
    };
    // What the names do not give back: in raw, by runs.
    let named = encode(&r, kind).expect("decoded values encode");
    let mut run: Option<(Mem, Vec<u8>)> = None;
    for m in mems(kind) {
        let off = kind.offset(m).expect("in the record");
        if named[off] != rec[off] {
            match &mut run {
                Some((start, bytes)) if next(*start, bytes.len()) == Some(m) => {
                    bytes.push(rec[off])
                }
                _ => {
                    if let Some((start, bytes)) = run.take() {
                        r.raw.insert(start.address(), hex(&bytes));
                    }
                    run = Some((m, vec![rec[off]]));
                }
            }
        }
    }
    if let Some((start, bytes)) = run {
        r.raw.insert(start.address(), hex(&bytes));
    }
    r
}

fn value(s: String) -> Error {
    Error::Value(s)
}

fn encode(r: &Record, kind: Kind) -> Result<Vec<u8>, Error> {
    let mut rec = vec![0u8; kind.size()];
    rec[..4].copy_from_slice(kind.magic());
    let mut put = |m: Mem, v: u8| -> Result<(), Error> {
        let off = kind
            .offset(m)
            .ok_or_else(|| value(format!("{} is not in this record", m.address())))?;
        rec[off] = v;
        Ok(())
    };
    for (i, b) in r.saves.to_be_bytes().into_iter().enumerate() {
        put(Mem::Ca(i as u8), b)?;
    }
    if r.coins > 999 {
        return Err(value(format!("coins {}: at most 999", r.coins)));
    }
    put(Mem::Ca(0x04), (r.coins / 100) as u8)?;
    put(Mem::Ca(0x05), to_bcd((r.coins % 100) as u8))?;
    put(Mem::Ca(0x06), r.stage)?;
    if r.best_times.len() != LEVELS {
        return Err(value(format!("best_times: {LEVELS}, one a level")));
    }
    for (l, t) in r.best_times.iter().enumerate() {
        let (a, b) = match t {
            None => (0xaa, 0xaa),
            Some(t) => {
                let bad = || value(format!("best_times: \"{t}\" is not M:SS"));
                let (m, s) = t.split_once(':').ok_or_else(bad)?;
                let m: u8 = m.trim().parse().map_err(|_| bad())?;
                let s: u8 = s.trim().parse().map_err(|_| bad())?;
                if m > 99 || s > 59 {
                    return Err(bad());
                }
                (to_bcd(m), to_bcd(s))
            }
        };
        put(Mem::Ca(0x07 + 2 * l as u8), a)?;
        put(Mem::Ca(0x08 + 2 * l as u8), b)?;
    }
    let hundreds = u8::try_from(r.treasure_count / 100)
        .map_err(|_| value(format!("treasure_count {}: too many", r.treasure_count)))?;
    put(Mem::Ca(0x39), hundreds)?;
    put(Mem::Ca(0x3a), to_bcd((r.treasure_count % 100) as u8))?;
    put(
        Mem::Ca(0x3b),
        (u8::from(r.night) << 4) | (u8::from(r.night_switch_due) << 7) | u8::from(r.map_night),
    )?;
    put(Mem::Ca(0x3c), r.event)?;
    put(Mem::Ca(0x3d), u8::from(r.game_beaten) << 1)?;
    let mut music = [0u8; 4];
    for &l in &r.music_coins {
        if !(1..=LEVELS as u8).contains(&l) {
            return Err(value(format!("music_coins: level {l}: 1 to {LEVELS}")));
        }
        music[usize::from(l - 1) / 8] |= 1 << ((l - 1) % 8);
    }
    for (i, b) in music.into_iter().enumerate() {
        put(Mem::Ca(0x3e + i as u8), b)?;
    }
    if r.golf.len() != 4 {
        return Err(value("golf: four courses".into()));
    }
    for (c, v) in r.golf.iter().enumerate() {
        put(Mem::Ca(0x42 + c as u8), v.unwrap_or(0xaa))?;
    }
    put(Mem::Ca(0x46), u8::from(r.english))?;
    // Treasure 0's bit is always set.
    let mut bits = [0u8; 13];
    bits[0] = 1;
    for &n in &r.treasures {
        if !(1..=crate::TREASURES as u8).contains(&n) {
            return Err(value(format!("treasures: {n}: 1 to 100")));
        }
        bits[usize::from(n / 8)] |= 1 << (n % 8);
    }
    for (i, b) in bits.into_iter().enumerate() {
        put(Mem::Bank2(i as u8), b)?;
    }
    put(Mem::Bank2(0x0f), r.level)?;
    if r.open_ca47.len() != 20 {
        return Err(value(format!(
            "open_ca47: {} bytes, not 20",
            r.open_ca47.len()
        )));
    }
    for (i, &b) in r.open_ca47.iter().enumerate() {
        put(Mem::Ca(0x47 + i as u8), b)?;
    }
    put(Mem::Bank2(0x0d), r.open_d00d)?;
    put(Mem::Bank2(0x0e), r.open_d00e)?;
    put(Mem::Bank2(0x10), r.open_d010)?;
    if let Some(l) = &r.in_level {
        if kind != Kind::Game {
            return Err(value("in_level: only in the game in progress".into()));
        }
        let (ca, bank1) = l.to_bytes()?;
        for (o, b) in ca {
            put(Mem::Ca(o), b)?;
        }
        for (i, b) in bank1.into_iter().enumerate() {
            put(Mem::Bank1(i as u16), b)?;
        }
    } else if kind == Kind::Game {
        return Err(value("in_level: the game in progress needs it".into()));
    }
    for (at, h) in &r.raw {
        let start = Mem::parse(at).ok_or_else(|| value(format!("raw: \"{at}\" is no address")))?;
        for (i, b) in unhex(h, "raw")?.into_iter().enumerate() {
            let m = next(start, i)
                .ok_or_else(|| value(format!("raw: {at} runs past its part of WRAM")))?;
            put(m, b)?;
        }
    }
    Ok(rec)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str, what: &str) -> Result<Vec<u8>, Error> {
    let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !s.len().is_multiple_of(2) {
        return Err(value(format!(
            "{what}: an odd number of hexadecimal digits"
        )));
    }
    s.chunks(2)
        .map(|p| {
            std::str::from_utf8(p)
                .ok()
                .and_then(|p| u8::from_str_radix(p, 16).ok())
                .ok_or_else(|| value(format!("{what}: not hexadecimal")))
        })
        .collect()
}

/// The time now, UTC, ISO 8601 (to the second).
pub fn now_utc() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    utc(secs)
}

/// Seconds since 1970 as an ISO 8601 date and time (the civil calendar from day numbers).
pub fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(s: &Save) -> Save {
        from_json(&to_json(s, &Extra::default())).unwrap().0
    }

    #[test]
    fn a_new_game_round_trips_byte_for_byte() {
        let s = Save::new_game();
        assert!(round(&s) == s);
        let f = File::from_save(&s);
        let p = f.progress.as_ref().unwrap();
        assert_eq!(p.copies, ["A", "B"]);
        assert!(f.game.is_none() && f.other.is_empty());
        // Every byte has a name: nothing in raw.
        assert!(p.raw.is_empty(), "{:?}", p.raw);
        assert_eq!((p.open_d00d, p.open_d00e), (0xff, 0x1b));
    }

    #[test]
    fn edits_by_name_are_the_editors_edits() {
        let mut s = Save::new_game();
        s.set_coins(456).unwrap();
        s.set_treasure(7, true).unwrap();
        s.set_treasure(100, true).unwrap();
        s.set_best_time(25, Some((12, 3))).unwrap();
        s.set_golf(4, Some(31)).unwrap();
        s.set_music_coins(25, true).unwrap();
        s.set_night(true).unwrap();
        s.set_cleared(true).unwrap();
        s.set_english(false).unwrap();
        s.set_level(9).unwrap();
        let mut f = File::from_save(&Save::new_game());
        {
            let p = f.progress.as_mut().unwrap();
            p.coins = 456;
            p.treasures = vec![7, 100];
            p.treasure_count = 2;
            p.best_times[24] = Some("12:03".into());
            p.golf[3] = Some(31);
            p.music_coins = vec![25];
            p.night = true;
            p.map_night = true;
            p.game_beaten = true;
            p.english = false;
            p.level = 9;
        }
        assert!(f.to_save().unwrap() == s);
        assert!(File::from_save(&s) == f);
    }

    #[test]
    fn odd_bytes_go_to_raw_and_come_back() {
        let mut s = Save::new_game();
        for (m, v) in [
            (Mem::Ca(0x04), 0x31), // a digit where the game keeps none
            (Mem::Ca(0x08), 0x30), // half a time
            (Mem::Ca(0x3b), 0x4c),
            (Mem::Ca(0x50), 7),
            (Mem::Ca(0x51), 8),
            (Mem::Bank2(0), 0),
        ] {
            s.set(m, v).unwrap();
        }
        s.bytes[0x1234] = 0x56;
        assert!(round(&s) == s);
        let f = File::from_save(&s);
        let p = f.progress.as_ref().unwrap();
        assert_eq!(p.open_ca47[9..11], [7, 8]);
        assert_eq!(
            p.raw.keys().collect::<Vec<_>>(),
            ["2:D000", "CA04", "CA07", "CA3B"]
        );
        assert_eq!(f.other["1234"], "56");
    }

    #[test]
    fn a_game_in_progress_with_its_level() {
        let mut s = Save::new_game();
        // A game record in copies C and D, as continuing leaves it.
        let p = &COPIES[0];
        let mut rec = vec![0u8; Kind::Game.size()];
        rec[..4].copy_from_slice(Kind::Game.magic());
        let progress = s.bytes[p.at + 4..p.at + 4 + 0x5b].to_vec();
        rec[4..4 + 0x5b].copy_from_slice(&progress);
        rec[4 + 0x5b] = 0xa0; // red and blue opened
        rec[4 + 0x60] = 0x12;
        rec[4 + 0xca + 0x0f] = 1;
        rec[4 + 0xca + 0x11 + 3] = 0x99;
        for c in COPIES.iter().filter(|c| c.kind == Kind::Game) {
            s.bytes[c.at..c.at + rec.len()].copy_from_slice(&rec);
        }
        s.bytes[0x0000] = 0;
        s.bytes[0x0800] = 0;
        for (i, b) in s.bytes[0x2000..0x8000].iter_mut().enumerate() {
            *b = (i * 7 % 251) as u8;
        }
        s.fix();
        assert!(s.has_game());
        let f = File::from_save(&s);
        let g = f.game.as_ref().unwrap();
        assert_eq!(g.copies, ["C", "D"]);
        let l = g.in_level.as_ref().unwrap();
        assert_eq!(l.chests_opened, ["red", "blue"]);
        assert_eq!(l.open["CA5C"][4], 0x12);
        assert_eq!(l.objects[0].as_ref().unwrap().y, 0x99);
        assert!(l.objects[1..].iter().all(Option::is_none));
        assert_eq!(l.map.len(), 0x3000 / ROW);
        let back = f.to_save().unwrap();
        assert!(File::from_save(&back) == f);
        // The copies cleared by continuing stay cleared; everything the game reads is the same.
        assert_eq!(&back.bytes[0..4], &[0; 4]);
        assert_eq!(back.bytes[0x0400..0x0629], s.bytes[0x0400..0x0629]);
        assert_eq!(back.bytes[0x2000..], s.bytes[0x2000..]);
        let state = |s: &Save| -> Vec<(bool, bool)> {
            s.copies().iter().map(|c| (c.present, c.valid())).collect()
        };
        assert_eq!(state(&back), state(&s));
    }

    /// A save with a game in progress in a level, its objects and its map.
    fn in_a_level() -> Save {
        let mut s = Save::new_game();
        let mut rec = vec![0u8; Kind::Game.size()];
        rec[..4].copy_from_slice(Kind::Game.magic());
        let p = &COPIES[0];
        rec[4..4 + 0x5b].copy_from_slice(&s.bytes[p.at + 4..p.at + 4 + 0x5b]);
        rec[4 + 0xca..4 + 0xca + 0x11].copy_from_slice(&s.bytes[p.at + 4 + 0x5b..p.at + 4 + 0x6c]);
        for (i, b) in rec[4 + 0x5c..4 + 0xca].iter_mut().enumerate() {
            *b = (i * 13 % 256) as u8;
        }
        for (i, b) in rec[4 + 0xca + 0x11..].iter_mut().enumerate() {
            *b = (i * 29 % 256) as u8;
        }
        rec[4 + 0x5b] = 0x30;
        for c in COPIES.iter().filter(|c| c.kind == Kind::Game) {
            s.bytes[c.at..c.at + rec.len()].copy_from_slice(&rec);
        }
        for (i, b) in s.bytes[0x2000..0x8000].iter_mut().enumerate() {
            *b = (i * 7 % 251) as u8;
        }
        s.bytes[0x0fe0] = 3;
        s.fix();
        s
    }

    #[test]
    fn every_byte_of_a_level_has_a_place_and_comes_back() {
        let s = in_a_level();
        assert!(round(&s) == s);
        let f = File::from_save(&s);
        assert_eq!(f.open_0fe0.as_ref().map(|b| b[0]), Some(3));
        assert!(f.other.is_empty(), "{:?}", f.other);
        let g = f.game.as_ref().unwrap();
        assert!(g.raw.is_empty(), "{:?}", g.raw);
        // An object moved by name.
        let mut f2 = f.clone();
        let l = f2.game.as_mut().unwrap().in_level.as_mut().unwrap();
        let o = l.objects[2].as_mut().unwrap();
        o.x = 0x1234;
        o.in_use = !o.in_use;
        let back = f2.to_save().unwrap();
        let slot = |s: &Save| {
            let at = COPIES.iter().find(|c| c.kind == Kind::Game).unwrap().at;
            let o = at + Kind::Game.offset(Mem::Bank1(2 * 32)).unwrap();
            s.bytes[o..o + 7].to_vec()
        };
        let (a, b) = (slot(&s), slot(&back));
        assert_eq!(b[0], a[0] ^ 1);
        assert_eq!(b[5..7], [0x34, 0x12]);
    }

    #[test]
    fn mistakes_are_named() {
        let text = to_json(&Save::new_game(), &Extra::default());
        let bad = |from: &str, to: &str| match from_json(&text.replacen(from, to, 1)) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("{to} taken"),
        };
        assert!(bad("\"coins\": 0", "\"coins\": 1000").contains("coins 1000"));
        assert!(bad("\"level\": 1", "\"levl\": 1").contains("level"));
        assert!(bad("\"version\": 2", "\"version\": 9").contains("version 9"));
        assert!(bad("\"version\": 2", "\"version\": 1").contains("version 1"));
        assert!(bad("\"treasures\": []", "\"treasures\": [101]").contains("101"));
    }

    #[test]
    fn extra_keeps_what_it_does_not_know() {
        let mut e = Extra {
            writes: 3,
            ..Extra::default()
        };
        e.more
            .insert("notes".into(), Value::String("before the boss".into()));
        let (_, back) = from_json(&to_json(&Save::new_game(), &e)).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn dates() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc(1_796_259_661), "2026-12-03T01:01:01Z");
    }

    #[test]
    fn raw_battery_ram_is_not_json() {
        assert!(!is_json(&Save::new_game().bytes));
        assert!(is_json(b"  {\"format\": 1}"));
    }
}
