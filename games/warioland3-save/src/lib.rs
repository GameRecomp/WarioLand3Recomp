// SPDX-License-Identifier: MIT
//! Wario Land 3's battery RAM (32 KiB), read and written as the game does (docs/SAVES.md has the
//! layout in full; found by watching the game save and load, 2026-12-03).
//!
//! Two kinds of record, each a copy of WRAM the game keeps its state in:
//!
//! - the **progress** record (`war3`): the save counter, coins, best times, the treasures and
//!   the rest that outlasts a level; two copies, at 0x0380 and 0x0B80;
//! - the **game** record (`WAR3`): all of that and the game in progress (the level, Wario,
//!   the objects), written by "save" in the pause menu; four copies, at 0x0000, 0x0800, 0x0400
//!   and 0x0C00, with the level's map and objects in cartridge RAM banks 1 to 3 beside them.
//!
//! Every record and both level areas have a 16-bit sum (of the bytes after the magic, high byte
//! first) kept three times; the game takes the value two of the three agree on and clears a
//! record whose sum does not match it. An edit here goes into every copy that holds the byte and
//! all the sums are made again, so the game takes the file as its own.

pub mod json;

use std::fmt;
use std::ops::Range;

/// The battery RAM's size.
pub const SIZE: usize = 0x8000;
/// Levels (each with four treasures and a best time).
pub const LEVELS: usize = 25;
/// Treasures, numbered 1 to 100.
pub const TREASURES: usize = 100;

/// Where the three copies of every sum are, and the byte before them that the game sets while it
/// writes (0 when a save finished).
const CHECK_BASES: [usize; 3] = [0x0790, 0x07e0, 0x0fa0];

/// A place in the WRAM the records copy: the game's names for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mem {
    /// WRAM 0xCA00 + offset (bank 0).
    Ca(u8),
    /// WRAM bank 2's 0xD000 + offset (0..0x11).
    Bank2(u8),
    /// WRAM bank 1's 0xD000 + offset (0..0x14A; game records only).
    Bank1(u16),
}

impl Mem {
    /// The address and bank as the game sees it, for display.
    pub fn address(self) -> String {
        match self {
            Mem::Ca(o) => format!("{:04X}", 0xca00 + u16::from(o)),
            Mem::Bank2(o) => format!("2:{:04X}", 0xd000 + u16::from(o)),
            Mem::Bank1(o) => format!("1:{:04X}", 0xd000 + o),
        }
    }

    /// Parses `ca3b`, `2:d00f`, `1:d010` (hexadecimal, as [`Mem::address`] writes them).
    pub fn parse(s: &str) -> Option<Mem> {
        let s = s.to_ascii_lowercase();
        let hex = |t: &str| u16::from_str_radix(t.trim_start_matches("0x"), 16).ok();
        if let Some(t) = s.strip_prefix("2:") {
            let a = hex(t)?;
            return (0xd000..0xd011)
                .contains(&a)
                .then(|| Mem::Bank2((a - 0xd000) as u8));
        }
        if let Some(t) = s.strip_prefix("1:") {
            let a = hex(t)?;
            return (0xd000..0xd14a)
                .contains(&a)
                .then(|| Mem::Bank1(a - 0xd000));
        }
        let a = hex(&s)?;
        (0xca00..0xcaca)
            .contains(&a)
            .then(|| Mem::Ca((a - 0xca00) as u8))
    }
}

/// A record's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Progress,
    Game,
}

impl Kind {
    pub fn magic(self) -> &'static [u8; 4] {
        match self {
            Kind::Progress => b"war3",
            Kind::Game => b"WAR3",
        }
    }

    /// The bytes after the magic the game's sum covers. For a game record that is not all of
    /// it: the game sums the last part (bank 1's 330 bytes) with a loop that ends after its
    /// second byte, and checks it the same way.
    pub fn summed(self) -> usize {
        match self {
            Kind::Progress => self.size() - 4,
            Kind::Game => 0xca + 0x11 + 2,
        }
    }

    /// The record's length with its magic.
    pub fn size(self) -> usize {
        match self {
            Kind::Progress => 4 + 0x5b + 0x11,
            Kind::Game => 4 + 0xca + 0x11 + 0x14a,
        }
    }

    /// Where `mem` lies in a record of this kind, if it holds it.
    pub fn offset(self, mem: Mem) -> Option<usize> {
        match (self, mem) {
            (Kind::Progress, Mem::Ca(o)) if o < 0x5b => Some(4 + usize::from(o)),
            (Kind::Progress, Mem::Bank2(o)) if o < 0x11 => Some(4 + 0x5b + usize::from(o)),
            (Kind::Game, Mem::Ca(o)) if o < 0xca => Some(4 + usize::from(o)),
            (Kind::Game, Mem::Bank2(o)) if o < 0x11 => Some(4 + 0xca + usize::from(o)),
            (Kind::Game, Mem::Bank1(o)) if o < 0x14a => Some(4 + 0xca + 0x11 + usize::from(o)),
            _ => None,
        }
    }
}

/// One copy of a record: where it is and where its sum is kept (from each check base).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copy {
    pub kind: Kind,
    pub at: usize,
    pub check: usize,
    pub name: &'static str,
}

/// Every copy, in the order the game looks at them when it starts.
pub const COPIES: [Copy; 6] = [
    Copy {
        kind: Kind::Progress,
        at: 0x0380,
        check: 1,
        name: "progress A",
    },
    Copy {
        kind: Kind::Game,
        at: 0x0000,
        check: 5,
        name: "game A",
    },
    Copy {
        kind: Kind::Game,
        at: 0x0400,
        check: 9,
        name: "game C",
    },
    Copy {
        kind: Kind::Progress,
        at: 0x0b80,
        check: 3,
        name: "progress B",
    },
    Copy {
        kind: Kind::Game,
        at: 0x0800,
        check: 7,
        name: "game B",
    },
    Copy {
        kind: Kind::Game,
        at: 0x0c00,
        check: 11,
        name: "game D",
    },
];

/// The two level areas a game record keeps (the level's map and objects), and where their sums
/// are: cartridge RAM bank 1 with the first half of bank 2, and bank 3 with the second half.
pub const AREAS: [(&str, usize, [Range<usize>; 2]); 2] = [
    ("level area 1", 13, [0x2000..0x4000, 0x4000..0x5000]),
    ("level area 2", 15, [0x6000..0x8000, 0x5000..0x6000]),
];

/// The chests' colours, in the order a level lists its treasures.
pub const COLOURS: [&str; 4] = ["grey", "red", "green", "blue"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Size(usize),
    NoRecord(Mem),
    Value(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Size(n) => write!(f, "{n} bytes: a Wario Land 3 save has {SIZE}"),
            Error::NoRecord(m) => write!(
                f,
                "no valid record holds {} (the game record exists only after \"save\" in the pause menu)",
                m.address()
            ),
            Error::Value(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for Error {}

/// How one copy stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyState {
    pub copy: Copy,
    /// The magic is there.
    pub present: bool,
    /// The three stored sums.
    pub stored: [u16; 3],
    /// The sum of the record's bytes.
    pub sum: u16,
}

impl CopyState {
    /// The value the game takes: the one at least two agree on.
    pub fn agreed(&self) -> Option<u16> {
        let [a, b, c] = self.stored;
        if a == b || a == c {
            Some(a)
        } else if b == c {
            Some(b)
        } else {
            None
        }
    }

    /// The game would load it.
    pub fn valid(&self) -> bool {
        self.present && self.agreed() == Some(self.sum)
    }
}

/// The 16-bit sum the game keeps: every byte added.
pub fn sum(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0u16, |s, &b| s.wrapping_add(u16::from(b)))
}

/// A whole battery RAM.
#[derive(Clone, PartialEq, Eq)]
pub struct Save {
    pub bytes: Vec<u8>,
}

impl Save {
    pub fn new(bytes: Vec<u8>) -> Result<Save, Error> {
        if bytes.len() != SIZE {
            return Err(Error::Size(bytes.len()));
        }
        Ok(Save { bytes })
    }

    /// The battery RAM as the game leaves it after a new game's first save (for tests): one
    /// progress record, English, no time, no treasure.
    pub fn new_game() -> Save {
        let mut s = Save {
            bytes: vec![0xff; SIZE],
        };
        for c in COPIES {
            s.bytes[c.at..c.at + 4].fill(0);
        }
        for base in CHECK_BASES {
            s.bytes[base] = 0;
        }
        for c in COPIES.iter().filter(|c| c.kind == Kind::Progress) {
            let r = &mut s.bytes[c.at..c.at + Kind::Progress.size()];
            r.fill(0);
            r[..4].copy_from_slice(Kind::Progress.magic());
        }
        let mut fresh = |m: Mem, v: u8| s.write_all(m, v);
        for i in 0..2 * LEVELS {
            fresh(Mem::Ca(0x07 + i as u8), 0xaa);
        }
        for i in 0..4 {
            fresh(Mem::Ca(0x42 + i), 0xaa);
        }
        fresh(Mem::Ca(0x46), 1);
        fresh(Mem::Ca(0x03), 1);
        fresh(Mem::Bank2(0x00), 1);
        fresh(Mem::Bank2(0x0d), 0xff);
        fresh(Mem::Bank2(0x0e), 0x1b);
        fresh(Mem::Bank2(0x0f), 1);
        s.fix();
        s
    }

    fn record(&self, c: &Copy) -> &[u8] {
        &self.bytes[c.at..c.at + c.kind.size()]
    }

    fn stored(&self, check: usize) -> [u16; 3] {
        CHECK_BASES.map(|b| u16::from_be_bytes([self.bytes[b + check], self.bytes[b + check + 1]]))
    }

    fn store(&mut self, check: usize, v: u16) {
        for b in CHECK_BASES {
            self.bytes[b + check..b + check + 2].copy_from_slice(&v.to_be_bytes());
        }
    }

    /// How every copy stands.
    pub fn copies(&self) -> Vec<CopyState> {
        COPIES
            .iter()
            .map(|c| {
                let r = self.record(c);
                CopyState {
                    copy: *c,
                    present: &r[..4] == c.kind.magic(),
                    stored: self.stored(c.check),
                    sum: sum(&r[4..4 + c.kind.summed()]),
                }
            })
            .collect()
    }

    /// Whether a game is saved in progress (a valid game record).
    pub fn has_game(&self) -> bool {
        self.copies()
            .iter()
            .any(|s| s.copy.kind == Kind::Game && s.valid())
    }

    /// The level areas: name, stored sums, the sum of their bytes.
    pub fn areas(&self) -> Vec<(&'static str, [u16; 3], u16)> {
        AREAS
            .iter()
            .map(|(name, check, ranges)| {
                let s = ranges
                    .iter()
                    .fold(0u16, |a, r| a.wrapping_add(sum(&self.bytes[r.clone()])));
                (*name, self.stored(*check), s)
            })
            .collect()
    }

    /// Whether the game was cut off while saving (it then repairs the records at start).
    pub fn interrupted(&self) -> bool {
        CHECK_BASES.iter().any(|&b| self.bytes[b] != 0)
    }

    /// The byte at `mem` as the game would have it: from the game in progress when there is one
    /// (CONTINUE loads it), else from the progress; the first valid copy of either.
    pub fn get(&self, mem: Mem) -> Option<u8> {
        let states = self.copies();
        [Kind::Game, Kind::Progress].iter().find_map(|&k| {
            states
                .iter()
                .filter(|s| s.copy.kind == k && s.valid())
                .find_map(|s| Some(self.bytes[s.copy.at + s.copy.kind.offset(mem)?]))
        })
    }

    /// The bytes both kinds hold where the game in progress and the progress differ (normal: the
    /// progress is written less often), as (place, game, progress).
    pub fn differences(&self) -> Vec<(Mem, u8, u8)> {
        let states = self.copies();
        let first = |k: Kind| states.iter().find(|s| s.copy.kind == k && s.valid());
        let (Some(g), Some(p)) = (first(Kind::Game), first(Kind::Progress)) else {
            return Vec::new();
        };
        (0..0x5b)
            .map(Mem::Ca)
            .chain((0..0x11).map(Mem::Bank2))
            .filter_map(|m| {
                let a = self.bytes[g.copy.at + Kind::Game.offset(m)?];
                let b = self.bytes[p.copy.at + Kind::Progress.offset(m)?];
                (a != b).then_some((m, a, b))
            })
            .collect()
    }

    /// Writes `mem` into every present copy that holds it (without the sums: [`Save::fix`]).
    fn write_all(&mut self, mem: Mem, v: u8) -> usize {
        let mut n = 0;
        for s in self.copies() {
            if !s.present {
                continue;
            }
            if let Some(off) = s.copy.kind.offset(mem) {
                self.bytes[s.copy.at + off] = v;
                n += 1;
            }
        }
        n
    }

    /// Sets `mem` in every copy that holds it and makes the sums again.
    pub fn set(&mut self, mem: Mem, v: u8) -> Result<(), Error> {
        if self.get(mem).is_none() {
            return Err(Error::NoRecord(mem));
        }
        self.write_all(mem, v);
        self.fix();
        Ok(())
    }

    /// Makes every sum again (of the copies present; of the level areas when a game record is),
    /// and clears the marks of an interrupted save.
    pub fn fix(&mut self) {
        let any_game = self
            .copies()
            .iter()
            .any(|s| s.present && s.copy.kind == Kind::Game);
        for s in self.copies() {
            if s.present {
                self.store(s.copy.check, s.sum);
            }
        }
        if any_game {
            for ((_, check, _), (_, _, v)) in AREAS.iter().zip(self.areas()) {
                self.store(*check, v);
            }
        }
        for b in CHECK_BASES {
            self.bytes[b] = 0;
        }
    }

    /// Copies the first valid record of each kind over its other copies (repairs a damaged one).
    pub fn sync(&mut self) {
        let states = self.copies();
        for kind in [Kind::Progress, Kind::Game] {
            let Some(src) = states.iter().find(|s| s.copy.kind == kind && s.valid()) else {
                continue;
            };
            let data = self.record(&src.copy).to_vec();
            for c in COPIES.iter().filter(|c| c.kind == kind) {
                self.bytes[c.at..c.at + kind.size()].copy_from_slice(&data);
            }
        }
        self.fix();
    }

    /// Removes the game in progress (as the game does with a bad record: its magic cleared), so
    /// the title offers a new game from the progress.
    pub fn drop_game(&mut self) {
        for c in COPIES.iter().filter(|c| c.kind == Kind::Game) {
            self.bytes[c.at..c.at + 4].fill(0);
        }
        self.fix();
    }

    // The progress by name.

    fn need(&self, mem: Mem) -> Result<u8, Error> {
        self.get(mem).ok_or(Error::NoRecord(mem))
    }

    /// How often the game saved (it counts every save).
    pub fn counter(&self) -> Result<u32, Error> {
        let b = [0, 1, 2, 3].map(|i| self.get(Mem::Ca(i)).unwrap_or(0));
        self.need(Mem::Ca(0))?;
        Ok(u32::from_be_bytes(b))
    }

    pub fn set_counter(&mut self, v: u32) -> Result<(), Error> {
        for (i, b) in v.to_be_bytes().into_iter().enumerate() {
            self.set(Mem::Ca(i as u8), b)?;
        }
        Ok(())
    }

    /// The coins (0 to 999).
    pub fn coins(&self) -> Result<u16, Error> {
        let hi = self.need(Mem::Ca(0x04))?;
        let lo = self.need(Mem::Ca(0x05))?;
        Ok(u16::from(hi & 0x0f) * 100 + u16::from(from_bcd(lo)))
    }

    pub fn set_coins(&mut self, v: u16) -> Result<(), Error> {
        if v > 999 {
            return Err(Error::Value(format!("{v} coins: at most 999")));
        }
        self.set(Mem::Ca(0x04), (v / 100) as u8)?;
        self.set(Mem::Ca(0x05), to_bcd((v % 100) as u8))
    }

    /// A level's best time (minutes, seconds), none before it was played against the clock.
    pub fn best_time(&self, level: usize) -> Result<Option<(u8, u8)>, Error> {
        check_level(level)?;
        let a = self.need(Mem::Ca(0x07 + 2 * (level as u8 - 1)))?;
        let b = self.need(Mem::Ca(0x08 + 2 * (level as u8 - 1)))?;
        Ok(if a == 0xaa && b == 0xaa {
            None
        } else {
            Some((from_bcd(a), from_bcd(b)))
        })
    }

    pub fn set_best_time(&mut self, level: usize, t: Option<(u8, u8)>) -> Result<(), Error> {
        check_level(level)?;
        let (a, b) = match t {
            None => (0xaa, 0xaa),
            Some((m, s)) if m < 100 && s < 60 => (to_bcd(m), to_bcd(s)),
            Some((m, s)) => return Err(Error::Value(format!("{m}:{s:02}: not a time"))),
        };
        self.set(Mem::Ca(0x07 + 2 * (level as u8 - 1)), a)?;
        self.set(Mem::Ca(0x08 + 2 * (level as u8 - 1)), b)
    }

    /// The best result of the golf course (1 to 4; lower is better), none before it was played.
    pub fn golf(&self, course: usize) -> Result<Option<u8>, Error> {
        if !(1..=4).contains(&course) {
            return Err(Error::Value(format!("golf course {course}: 1 to 4")));
        }
        let v = self.need(Mem::Ca(0x41 + course as u8))?;
        Ok((v != 0xaa).then_some(v))
    }

    pub fn set_golf(&mut self, course: usize, v: Option<u8>) -> Result<(), Error> {
        if !(1..=4).contains(&course) {
            return Err(Error::Value(format!("golf course {course}: 1 to 4")));
        }
        self.set(Mem::Ca(0x41 + course as u8), v.unwrap_or(0xaa))
    }

    /// Whether treasure `n` (1 to 100) is found.
    pub fn treasure(&self, n: usize) -> Result<bool, Error> {
        check_treasure(n)?;
        Ok(self.need(Mem::Bank2((n / 8) as u8))? & (1 << (n % 8)) != 0)
    }

    /// Finds or loses treasure `n`, and counts the treasures again as the game does.
    pub fn set_treasure(&mut self, n: usize, found: bool) -> Result<(), Error> {
        check_treasure(n)?;
        let m = Mem::Bank2((n / 8) as u8);
        let v = self.need(m)?;
        let bit = 1 << (n % 8);
        self.set(m, if found { v | bit } else { v & !bit })?;
        self.recount()
    }

    /// The treasures found, as the game counts them.
    pub fn treasures_found(&self) -> Result<usize, Error> {
        let mut n = 0;
        for t in 1..=TREASURES {
            n += usize::from(self.treasure(t)?);
        }
        Ok(n)
    }

    /// The count the game keeps (it shows it, and makes it again from the treasures).
    pub fn treasure_count(&self) -> Result<usize, Error> {
        let hi = self.need(Mem::Ca(0x39))?;
        let lo = self.need(Mem::Ca(0x3a))?;
        Ok(usize::from(hi) * 100 + usize::from(from_bcd(lo)))
    }

    fn recount(&mut self) -> Result<(), Error> {
        let n = self.treasures_found()?;
        self.set(Mem::Ca(0x39), (n / 100) as u8)?;
        self.set(Mem::Ca(0x3a), to_bcd((n % 100) as u8))
    }

    /// A level's mark for all eight musical coins found (1 to 25).
    pub fn music_coins(&self, level: usize) -> Result<bool, Error> {
        check_level(level)?;
        let i = level - 1;
        Ok(self.need(Mem::Ca(0x3e + (i / 8) as u8))? & (1 << (i % 8)) != 0)
    }

    pub fn set_music_coins(&mut self, level: usize, on: bool) -> Result<(), Error> {
        check_level(level)?;
        let i = level - 1;
        let m = Mem::Ca(0x3e + (i / 8) as u8);
        let v = self.need(m)?;
        let bit = 1 << (i % 8);
        self.set(m, if on { v | bit } else { v & !bit })
    }

    /// The language (false: Japanese, true: English).
    pub fn english(&self) -> Result<bool, Error> {
        Ok(self.need(Mem::Ca(0x46))? != 0)
    }

    pub fn set_english(&mut self, on: bool) -> Result<(), Error> {
        self.set(Mem::Ca(0x46), u8::from(on))
    }

    /// Night (the time of day the next level is played in).
    pub fn night(&self) -> Result<bool, Error> {
        let v = self.need(Mem::Ca(0x3b))?;
        // A switch pending at the next return to the map turns the copy in bit 0 over; without
        // one bit 4 decides.
        Ok(if v & 0x80 != 0 {
            v & 1 == 0
        } else {
            v & 0x10 != 0
        })
    }

    /// Sets the time of day (bits 0 and 4) and drops a pending switch (bit 7).
    pub fn set_night(&mut self, on: bool) -> Result<(), Error> {
        let v = self.need(Mem::Ca(0x3b))? & !0x91;
        self.set(Mem::Ca(0x3b), if on { v | 0x11 } else { v })
    }

    /// The game is beaten (the title offers the time attack).
    pub fn cleared(&self) -> Result<bool, Error> {
        Ok(self.need(Mem::Ca(0x3d))? & 2 != 0)
    }

    pub fn set_cleared(&mut self, on: bool) -> Result<(), Error> {
        let v = self.need(Mem::Ca(0x3d))?;
        self.set(Mem::Ca(0x3d), if on { v | 2 } else { v & !2 })
    }

    /// The level Wario is in or was last in (1 to 25).
    pub fn level(&self) -> Result<u8, Error> {
        self.need(Mem::Bank2(0x0f))
    }

    pub fn set_level(&mut self, level: usize) -> Result<(), Error> {
        check_level(level)?;
        self.set(Mem::Bank2(0x0f), level as u8)
    }
}

fn check_level(level: usize) -> Result<(), Error> {
    if (1..=LEVELS).contains(&level) {
        Ok(())
    } else {
        Err(Error::Value(format!("level {level}: 1 to {LEVELS}")))
    }
}

fn check_treasure(n: usize) -> Result<(), Error> {
    if (1..=TREASURES).contains(&n) {
        Ok(())
    } else {
        Err(Error::Value(format!("treasure {n}: 1 to {TREASURES}")))
    }
}

pub fn from_bcd(b: u8) -> u8 {
    (b >> 4) * 10 + (b & 0x0f)
}

pub fn to_bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

/// Which treasure each level's chests hold, from the player's cartridge (the game's own table;
/// nothing of it is kept here).
#[derive(Debug, Clone)]
pub struct Chests {
    /// Per level (0 = level 1), the treasures of the grey, red, green and blue chest.
    pub levels: Vec<[u8; 4]>,
}

impl Chests {
    /// The table read from a Wario Land 3 cartridge image, when it is one.
    pub fn from_rom(rom: &[u8]) -> Option<Chests> {
        if rom.len() < 0x8000 || &rom[0x134..0x13e] != b"WARIOLAND3" {
            return None;
        }
        let t = &rom[0x198f..0x198f + 4 * LEVELS];
        let levels: Vec<[u8; 4]> = t.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        // Each treasure once: else this is not the table.
        let mut seen = [false; TREASURES + 1];
        for &n in levels.iter().flatten() {
            let n = usize::from(n);
            if !(1..=TREASURES).contains(&n) || seen[n] {
                return None;
            }
            seen[n] = true;
        }
        Some(Chests { levels })
    }

    /// The level (1 to 25) and colour of treasure `n`.
    pub fn place(&self, n: usize) -> Option<(usize, &'static str)> {
        self.levels.iter().enumerate().find_map(|(l, c)| {
            c.iter()
                .position(|&t| usize::from(t) == n)
                .map(|k| (l + 1, COLOURS[k]))
        })
    }

    /// The treasure in a level's chest.
    pub fn treasure(&self, level: usize, colour: &str) -> Option<usize> {
        let k = COLOURS.iter().position(|&c| c == colour)?;
        Some(usize::from(
            *self.levels.get(level.checked_sub(1)?)?.get(k)?,
        ))
    }
}

/// What a byte holds, as far as it is known (docs/SAVES.md); `None` where it is open.
pub fn describe(mem: Mem) -> Option<&'static str> {
    Some(match mem {
        Mem::Ca(0x00..=0x03) => "save counter (32 bits, high byte first)",
        Mem::Ca(0x04..=0x05) => "coins (BCD, 0-999)",
        Mem::Ca(0x06) => "current stage (the level times 8 and a part)",
        Mem::Ca(0x07..=0x38) => "best times, two BCD bytes a level (minutes, seconds; AA AA: none)",
        Mem::Ca(0x39..=0x3a) => "treasures found (BCD, counted again by the game)",
        Mem::Ca(0x3b) => "time of day (bit 4: night; bit 7: switch at the next return to the map; bit 0: the map's copy)",
        Mem::Ca(0x3c) => "event after one of nine special treasures (0x81-0x89), and flags",
        Mem::Ca(0x3d) => "flags (bit 1: game beaten, the title offers the time attack; bit 0 open)",
        Mem::Ca(0x3e..=0x41) => "all eight musical coins found, a bit a level (bit 0 of 0xCA3E: level 1)",
        Mem::Ca(0x42..=0x45) => "golf, best result of each course (AA: none)",
        Mem::Ca(0x46) => "language (0: Japanese, 1: English)",
        Mem::Ca(0x5b) => "the current level's chests (bits 4-7: grey, red, green, blue opened)",
        Mem::Ca(0x5c..=0xc9) => "game in progress (Wario, the camera, the level's state)",
        Mem::Bank2(0x00..=0x0c) => "treasures, a bit each (treasure n: bit n mod 8 of byte n / 8)",
        Mem::Bank2(0x0f) => "the level Wario is in or was last in (1-25)",
        Mem::Bank1(_) => "game in progress (the level's objects and state)",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_game_is_valid_and_empty() {
        let s = Save::new_game();
        let c = s.copies();
        assert!(c[0].valid() && c[3].valid(), "both progress copies");
        assert!(!s.has_game());
        assert_eq!(s.coins(), Ok(0));
        assert_eq!(s.treasures_found(), Ok(0));
        assert_eq!(s.best_time(1), Ok(None));
        assert_eq!(s.golf(4), Ok(None));
        assert_eq!(s.english(), Ok(true));
        assert_eq!(s.level(), Ok(1));
        assert!(!s.interrupted());
        assert_eq!(s.night(), Ok(false));
        assert_eq!(s.cleared(), Ok(false));
    }

    #[test]
    fn night_with_and_without_a_pending_switch() {
        let mut s = Save::new_game();
        for (v, night) in [
            (0x00, false),
            (0x10, true),
            (0x11, true),
            (0x80, true),
            (0x81, false),
        ] {
            s.set(Mem::Ca(0x3b), v).unwrap();
            assert_eq!(s.night(), Ok(night), "{v:02x}");
        }
        s.set_night(true).unwrap();
        assert_eq!(s.get(Mem::Ca(0x3b)), Some(0x11));
        s.set_night(false).unwrap();
        assert_eq!(s.get(Mem::Ca(0x3b)), Some(0x00));
        s.set_cleared(true).unwrap();
        assert_eq!(s.get(Mem::Ca(0x3d)), Some(0x02));
    }

    #[test]
    fn edits_reach_every_copy_and_the_sums() {
        let mut s = Save::new_game();
        s.set_coins(987).unwrap();
        s.set_treasure(37, true).unwrap();
        s.set_treasure(100, true).unwrap();
        s.set_best_time(25, Some((3, 7))).unwrap();
        s.set_golf(2, Some(31)).unwrap();
        s.set_music_coins(25, true).unwrap();
        s.set_english(false).unwrap();
        for c in s.copies().iter().filter(|c| c.present) {
            assert!(c.valid(), "{}", c.copy.name);
        }
        // The other copy alone gives the same values.
        let mut b = s.clone();
        b.bytes[0x0380] = 0;
        assert_eq!(b.coins(), Ok(987));
        assert_eq!(b.treasure(37), Ok(true));
        assert_eq!(b.treasure(36), Ok(false));
        assert_eq!(b.treasure_count(), Ok(2));
        assert_eq!(b.best_time(25), Ok(Some((3, 7))));
        assert_eq!(b.golf(2), Ok(Some(31)));
        assert_eq!(b.music_coins(25), Ok(true));
        assert_eq!(b.music_coins(24), Ok(false));
        assert_eq!(b.english(), Ok(false));
        // Bytes the game keeps as BCD.
        assert_eq!(b.get(Mem::Ca(0x05)), Some(0x87));
        assert_eq!(b.get(Mem::Ca(0x37)), Some(0x03));
    }

    #[test]
    fn a_bad_sum_is_not_loaded_and_fix_repairs_it() {
        let mut s = Save::new_game();
        s.bytes[0x0380 + 10] ^= 1;
        assert!(!s.copies()[0].valid());
        // The game reads the other copy.
        assert_eq!(s.coins(), Ok(0));
        s.fix();
        assert!(s.copies()[0].valid());
    }

    #[test]
    fn two_sums_of_three_decide() {
        let mut s = Save::new_game();
        s.bytes[0x0fa1] ^= 0xff;
        assert!(s.copies()[0].valid());
        s.bytes[0x07e1] ^= 0xff;
        assert!(!s.copies()[0].valid());
    }

    #[test]
    fn the_game_record_is_needed_for_its_own_bytes() {
        let mut s = Save::new_game();
        assert_eq!(s.set(Mem::Bank1(0), 1), Err(Error::NoRecord(Mem::Bank1(0))));
        assert_eq!(s.get(Mem::Ca(0x80)), None);
    }

    #[test]
    fn addresses_parse_back() {
        for m in [Mem::Ca(0x3b), Mem::Bank2(0x0f), Mem::Bank1(0x149)] {
            assert_eq!(Mem::parse(&m.address()), Some(m));
        }
        assert_eq!(Mem::parse("cb00"), None);
        assert_eq!(Mem::parse("2:d011"), None);
    }

    #[test]
    fn sums_of_three() {
        let mut s = Save::new_game();
        s.set_treasure(1, true).unwrap();
        let c = &s.copies()[0];
        assert_eq!(c.stored, [c.sum; 3]);
        assert_eq!(c.sum, sum(&s.bytes[0x384..0x3f0]));
    }
}
