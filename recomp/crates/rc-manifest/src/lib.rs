// SPDX-License-Identifier: MIT
//! The game manifests (`games/<id>/game.toml`) and the catalogue of the cartridges they pin.
//!
//! A manifest names a game, the ROM dumps it runs (by size and SHA-256, with what their header
//! says) and the discovery seeds and hints for the recompiler. [`Catalog::identify`] matches
//! bytes against every ROM of every manifest. Nothing here reads files except
//! [`Catalog::load_dir`]; the browser converter parses manifests built into it.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::Path;

pub type Error = String;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub game: Game,
    #[serde(default, rename = "rom")]
    pub roms: Vec<RomEntry>,
    #[serde(default)]
    pub discover: Discover,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_ja: Option<String>,
    /// File and folder names of the packages.
    pub stem: String,
}

/// One pinned cartridge dump.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RomEntry {
    pub id: String,
    /// The dump's name in the No-Intro catalogue.
    pub name: String,
    #[serde(default)]
    pub languages: Vec<String>,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub crc32: Option<String>,
    pub title: String,
    #[serde(default)]
    pub manufacturer: Option<String>,
    pub cart_type: u8,
    pub rom_banks: usize,
    pub ram_size: usize,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Seeds and hints for the code discovery (M2).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discover {
    /// Entry points as `"bank:address"` in hex (`"05:4a3c"`).
    #[serde(default)]
    pub seeds: Vec<String>,
    /// Routines that dispatch through a table of 16-bit addresses placed right after the call (or
    /// `rst`) to them, indexed by A; the call never returns there.
    #[serde(default)]
    pub inline_tables: Vec<String>,
    /// Places that are data, not code, as `"bank:address"`: the discovery never decodes there.
    #[serde(default)]
    pub data: Vec<String>,
    /// The variable (hex address) in which the game keeps the ROM bank it mapped.
    #[serde(default)]
    pub bank_shadow: Option<String>,
    /// A file beside the manifest with more seeds, one `bank:address` a line (`recomp seeds`
    /// writes it from run traces).
    #[serde(default)]
    pub seeds_file: Option<String>,
    /// The seeds read from `seeds_file` ([`Manifest::add_seeds`]).
    #[serde(skip)]
    pub file_seeds: Vec<String>,
}

impl Discover {
    /// The seeds as (bank, address): the manifest's and the seeds file's.
    pub fn seed_list(&self) -> Result<Vec<(u16, u16)>, Error> {
        self.seeds
            .iter()
            .chain(&self.file_seeds)
            .map(|s| parse_bank_addr(s))
            .collect()
    }

    pub fn inline_table_list(&self) -> Result<Vec<(u16, u16)>, Error> {
        self.inline_tables
            .iter()
            .map(|s| parse_bank_addr(s))
            .collect()
    }

    pub fn data_list(&self) -> Result<Vec<(u16, u16)>, Error> {
        self.data.iter().map(|s| parse_bank_addr(s)).collect()
    }

    pub fn bank_shadow_addr(&self) -> Result<Option<u16>, Error> {
        self.bank_shadow
            .as_deref()
            .map(|s| u16::from_str_radix(s, 16).map_err(|e| format!("bank_shadow {s:?}: {e}")))
            .transpose()
    }
}

/// `"bank:address"` in hex, both without `0x`.
pub fn parse_bank_addr(s: &str) -> Result<(u16, u16), Error> {
    let (b, a) = s
        .split_once(':')
        .ok_or_else(|| format!("{s:?}: expected bank:address"))?;
    let b = u16::from_str_radix(b, 16).map_err(|e| format!("{s:?}: bank: {e}"))?;
    let a = u16::from_str_radix(a, 16).map_err(|e| format!("{s:?}: address: {e}"))?;
    if a >= 0x8000 && !(0xc000..0xfffe).contains(&a) {
        return Err(format!("{s:?}: not a code address"));
    }
    if a < 0x4000 && b != 0 {
        return Err(format!("{s:?}: addresses below 0x4000 are in bank 0"));
    }
    Ok((b, a))
}

impl Manifest {
    /// Adds the lines of the seeds file (`# comments` and blank lines skipped).
    pub fn add_seeds(&mut self, text: &str) -> Result<(), Error> {
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if !line.is_empty() {
                parse_bank_addr(line).map_err(|e| format!("seeds file: {e}"))?;
                self.discover.file_seeds.push(line.to_string());
            }
        }
        Ok(())
    }

    pub fn parse(text: &str) -> Result<Manifest, Error> {
        let m: Manifest = toml::from_str(text).map_err(|e| e.to_string())?;
        m.check()?;
        Ok(m)
    }

    /// The manifest's own consistency: hashes in form, sizes in banks, seeds in form.
    pub fn check(&self) -> Result<(), Error> {
        if self.schema != 1 {
            return Err(format!("schema {} (expected 1)", self.schema));
        }
        for r in &self.roms {
            let hex = |s: &str, n: usize| {
                s.len() == n && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
            };
            if !hex(&r.sha256, 64) {
                return Err(format!(
                    "rom {}: sha256 is not 64 lowercase hex digits",
                    r.id
                ));
            }
            if r.sha1.as_deref().is_some_and(|s| !hex(s, 40)) {
                return Err(format!("rom {}: sha1 is not 40 lowercase hex digits", r.id));
            }
            if r.crc32.as_deref().is_some_and(|s| !hex(s, 8)) {
                return Err(format!("rom {}: crc32 is not 8 lowercase hex digits", r.id));
            }
            if r.size != (r.rom_banks * rc_gb::ROM_BANK) as u64 {
                return Err(format!("rom {}: size is not rom_banks × 16 KiB", r.id));
            }
        }
        self.discover.seed_list()?;
        self.discover.inline_table_list()?;
        self.discover.data_list()?;
        self.discover.bank_shadow_addr()?;
        Ok(())
    }
}

/// Every manifest, and the ROMs they pin.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub games: Vec<Manifest>,
}

/// A file the catalogue knows.
#[derive(Debug, Clone, Copy)]
pub struct Hit<'a> {
    pub game: &'a Manifest,
    pub rom: &'a RomEntry,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Catalog {
    /// Every `<dir>/*/game.toml`, sorted by game id.
    pub fn load_dir(dir: &Path) -> Result<Catalog, Error> {
        let mut games = Vec::new();
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for e in entries {
            let path = e.map_err(|e| e.to_string())?.path().join("game.toml");
            if path.is_file() {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let mut m =
                    Manifest::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                if let Some(f) = m.discover.seeds_file.clone() {
                    let seeds_path = path.with_file_name(&f);
                    // A missing seeds file is no error: `recomp seeds` makes it.
                    if let Ok(text) = std::fs::read_to_string(&seeds_path) {
                        m.add_seeds(&text)
                            .map_err(|e| format!("{}: {e}", seeds_path.display()))?;
                    }
                }
                games.push(m);
            }
        }
        games.sort_by(|a, b| a.game.id.cmp(&b.game.id));
        Ok(Catalog { games })
    }

    pub fn from_texts(texts: &[&str]) -> Result<Catalog, Error> {
        let games = texts
            .iter()
            .map(|t| Manifest::parse(t))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Catalog { games })
    }

    /// The pinned ROM these bytes are, by size and SHA-256.
    pub fn identify(&self, bytes: &[u8]) -> Option<Hit<'_>> {
        let len = bytes.len() as u64;
        if !self
            .games
            .iter()
            .flat_map(|g| &g.roms)
            .any(|r| r.size == len)
        {
            return None;
        }
        let sha = sha256_hex(bytes);
        self.games.iter().find_map(|game| {
            game.roms
                .iter()
                .find(|r| r.size == len && r.sha256 == sha)
                .map(|rom| Hit { game, rom })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WL3: &str = include_str!("../../../../games/warioland3/game.toml");

    #[test]
    fn the_repository_manifest_is_consistent() {
        let m = Manifest::parse(WL3).unwrap();
        assert_eq!(m.game.id, "warioland3");
        assert_eq!(m.roms.len(), 1);
        let r = &m.roms[0];
        assert_eq!(r.cart_type, 0x1b);
        assert_eq!(
            rc_gb::CartType::from_code(r.cart_type).mbc,
            rc_gb::Mbc::Mbc5
        );
    }

    #[test]
    fn seeds_parse() {
        assert_eq!(parse_bank_addr("05:4a3c"), Ok((5, 0x4a3c)));
        assert_eq!(parse_bank_addr("0:0150"), Ok((0, 0x150)));
        assert!(parse_bank_addr("05:0150").is_err());
        assert!(parse_bank_addr("00:9000").is_err());
    }

    #[test]
    fn unknown_bytes_are_not_identified() {
        let c = Catalog::from_texts(&[WL3]).unwrap();
        assert!(c.identify(&[0u8; 0x8000]).is_none());
    }
}
