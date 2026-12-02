// SPDX-License-Identifier: MIT
//! From the dump to code, as the converter does it (CLI and page alike): the manifest built in,
//! discovery from its seeds (no traces), then Cranelift or WebAssembly.

use rc_manifest::{Catalog, Manifest};

/// The manifests built into the converter, with their seeds files.
const BUILT_IN: &[(&str, &str)] = &[(
    include_str!("../../../../games/warioland3/game.toml"),
    include_str!("../../../../games/warioland3/seeds.txt"),
)];

/// The built-in catalogue.
pub fn catalog() -> Result<Catalog, String> {
    let mut cat = Catalog::default();
    for (manifest, seeds) in BUILT_IN {
        let mut m = Manifest::parse(manifest)?;
        m.add_seeds(seeds)?;
        cat.games.push(m);
    }
    Ok(cat)
}

/// The code map of a pinned dump, and the dispatcher hints.
pub fn discover(
    catalog: &Catalog,
    rom: &[u8],
) -> Result<(rc_discover::CodeMap, Vec<(u16, u16)>), String> {
    let hit = catalog
        .identify(rom)
        .ok_or("not the dump this converter knows (docs/TARGETS.md)")?;
    let d = &hit.game.discover;
    let hints = rc_discover::Hints {
        seeds: d.seed_list()?,
        inline_tables: d.inline_table_list()?,
        data: d.data_list()?,
        bank_shadow: d.bank_shadow_addr()?,
    };
    let image = rc_gb::Rom::new(rom).map_err(|e| e.to_string())?;
    let map = rc_discover::discover(&image, &hints, &rc_discover::TraceData::default());
    Ok((map, hints.inline_tables))
}

/// Native code for `target`.
pub fn native(
    catalog: &Catalog,
    rom: &[u8],
    target: rc_emit_native::Target,
) -> Result<Vec<u8>, String> {
    let (map, tables) = discover(catalog, rom)?;
    let image = rc_gb::Rom::new(rom).map_err(|e| e.to_string())?;
    rc_emit_native::compile(&image, &map, &tables, target).map_err(|e| e.to_string())
}

/// The browser player's code module.
pub fn wasm(catalog: &Catalog, rom: &[u8]) -> Result<Vec<u8>, String> {
    let (map, tables) = discover(catalog, rom)?;
    let image = rc_gb::Rom::new(rom).map_err(|e| e.to_string())?;
    Ok(rc_emit_wasm::compile(&image, &map, &tables).module)
}

/// A package for the template's system: native code for each of its targets and the dump.
pub fn convert(catalog: &Catalog, template: &[u8], rom: &[u8]) -> Result<Vec<u8>, String> {
    let tpl = crate::template(template)?;
    let mut blobs = Vec::new();
    for &t in &tpl.targets {
        blobs.push((t, native(catalog, rom, t)?));
    }
    crate::package(&tpl, &blobs, rom)
}
