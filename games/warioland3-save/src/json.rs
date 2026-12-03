// SPDX-License-Identifier: MIT
//! The save as JSON (docs/SAVES.md, "The JSON save"): what the shell writes, readable and editable
//! by hand, made into the battery RAM when the game starts.
//!
//! Every byte the game reads has a place: the progress and the game in progress by name, the
//! game's own state (Wario, the camera, the objects, the level's map) as hexadecimal, the bytes no
//! name covers in `raw`, the bytes outside the records in `other`. A save made into JSON and back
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
/// The `version` this writes; files of a later one are refused.
pub const VERSION: u32 = 1;

/// Bytes a row of a level area's hexadecimal.
const ROW: usize = 64;

/// A whole save.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct File {
    pub format: String,
    pub version: u32,
    /// The progress record (`war3`); none before the first save.
    pub progress: Option<Record>,
    /// The game in progress (`WAR3`, "save" in the pause menu), with `in_level`.
    pub game: Option<Record>,
    /// Bytes of the battery RAM outside the records, their sums and the level areas that are not
    /// 0xFF, by offset (hexadecimal): none in the saves seen so far.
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
    /// The game in progress only: the level as it was saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_level: Option<InLevel>,
    /// Bytes the names above do not hold (or hold otherwise), by the game's address
    /// (`CA47`, `2:D00D`, `1:D010`): hexadecimal from there on, written last.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw: BTreeMap<String, String>,
}

/// The level of a game in progress.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct InLevel {
    /// The level's chests opened: grey, red, green, blue (0xCA5B bits 4–7).
    pub chests_opened: Vec<String>,
    /// Wario, the camera, the level's state: 0xCA5C–0xCAC9.
    pub state: String,
    /// WRAM bank 1's 0xD000–0xD149: the objects and the rest.
    pub objects: String,
    /// Cartridge RAM 0x2000–0x4FFF: level area 1 (the map), in rows.
    pub area1: Vec<String>,
    /// Cartridge RAM 0x6000–0x7FFF and 0x5000–0x5FFF: level area 2, in rows.
    pub area2: Vec<String>,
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
    let f: File = serde_json::from_str(text).map_err(|e| Error::Value(format!("JSON: {e}")))?;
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
            let areas = (kind == Kind::Game).then(|| {
                AREAS.map(|(_, _, ranges)| {
                    ranges
                        .iter()
                        .flat_map(|r| s.bytes[r.clone()].iter().copied())
                        .collect::<Vec<u8>>()
                })
            });
            Some(decode(bytes, kind, copies, areas))
        };
        let mut other = BTreeMap::new();
        let known = known_ranges();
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
        if self.version > VERSION {
            return Err(Error::Value(format!(
                "version {}: this program reads up to {VERSION}",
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
                for ((name, _, ranges), rows) in AREAS.iter().zip([&l.area1, &l.area2]) {
                    let data = unhex(&rows.concat(), name).map_err(ctx)?;
                    let len: usize = ranges.iter().map(|r| r.len()).sum();
                    if data.len() != len {
                        return Err(ctx(Error::Value(format!(
                            "{name}: {} bytes, not {len}",
                            data.len()
                        ))));
                    }
                    let mut at = 0;
                    for r in ranges {
                        s.bytes[r.clone()].copy_from_slice(&data[at..at + r.len()]);
                        at += r.len();
                    }
                }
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

fn decode(rec: &[u8], kind: Kind, copies: Vec<String>, areas: Option<[Vec<u8>; 2]>) -> Record {
    let get = |m: Mem| rec[kind.offset(m).expect("in the record")];
    let ca = |o: u8| get(Mem::Ca(o));
    let digits = |b: u8| from_bcd(b).min(99);
    let best_times = (0..LEVELS as u8)
        .map(|l| {
            let (a, b) = (ca(0x07 + 2 * l), ca(0x08 + 2 * l));
            (a != 0xaa || b != 0xaa).then(|| format!("{}:{:02}", digits(a), digits(b).min(59)))
        })
        .collect();
    let in_level = areas.map(|areas| InLevel {
        chests_opened: (0..4)
            .filter(|k| ca(0x5b) & (0x10 << k) != 0)
            .map(|k| COLOURS[k].to_string())
            .collect(),
        state: hex(&(0x5c..0xca).map(ca).collect::<Vec<_>>()),
        objects: hex(&(0..0x14a).map(|o| get(Mem::Bank1(o))).collect::<Vec<_>>()),
        area1: areas[0].chunks(ROW).map(hex).collect(),
        area2: areas[1].chunks(ROW).map(hex).collect(),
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
    if let Some(l) = &r.in_level {
        if kind != Kind::Game {
            return Err(value("in_level: only in the game in progress".into()));
        }
        let mut chests = 0;
        for c in &l.chests_opened {
            let k = COLOURS
                .iter()
                .position(|x| x.eq_ignore_ascii_case(c))
                .ok_or_else(|| value(format!("chests_opened: \"{c}\": grey, red, green, blue")))?;
            chests |= 0x10 << k;
        }
        put(Mem::Ca(0x5b), chests)?;
        let state = unhex(&l.state, "state")?;
        if state.len() != 0xca - 0x5c {
            return Err(value(format!("state: {} bytes, not 110", state.len())));
        }
        for (i, b) in state.into_iter().enumerate() {
            put(Mem::Ca(0x5c + i as u8), b)?;
        }
        let objects = unhex(&l.objects, "objects")?;
        if objects.len() != 0x14a {
            return Err(value(format!("objects: {} bytes, not 330", objects.len())));
        }
        for (i, b) in objects.into_iter().enumerate() {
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
        // Only the open bytes need raw.
        assert_eq!(p.raw.keys().collect::<Vec<_>>(), ["2:D00D"], "{:?}", p.raw);
        assert_eq!(p.raw["2:D00D"], "ff1b");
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
        assert_eq!(f.progress.as_ref().unwrap().raw["CA50"], "0708");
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
        assert_eq!(&l.state[8..10], "12");
        assert_eq!(&l.objects[6..8], "99");
        assert_eq!(l.area1.len(), 0x3000 / ROW);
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

    #[test]
    fn mistakes_are_named() {
        let text = to_json(&Save::new_game(), &Extra::default());
        let bad = |from: &str, to: &str| match from_json(&text.replacen(from, to, 1)) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("{to} taken"),
        };
        assert!(bad("\"coins\": 0", "\"coins\": 1000").contains("coins 1000"));
        assert!(bad("\"level\": 1", "\"levl\": 1").contains("level"));
        assert!(bad("\"version\": 1", "\"version\": 9").contains("version 9"));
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
