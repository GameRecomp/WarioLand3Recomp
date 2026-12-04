// SPDX-License-Identifier: MIT
//! The game's messages for translations (`warioland3::messages`), on the player's dump (in
//! `orig/`, never committed): `cargo test --release -p warioland3 --no-default-features --test
//! messages -- --ignored`. With `RC_LANG_DIR` set, the translation files there are checked
//! against them too: every message translated, no id that is none of them.

use warioland3::messages::{self, Dir, Source, LANGUAGES};

const ROM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
);

#[test]
#[ignore]
fn the_cartridge_gives_every_message() {
    let Ok(rom) = std::fs::read(ROM) else {
        eprintln!("{ROM} missing");
        return;
    };
    let all = messages::messages(&rom);
    let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
    // Every id of its form; the levels' names twice (the map's pictures, the temple's hint),
    // the temple's once; the talks' pages.
    assert!(ids.iter().all(|id| messages::is_id(id)), "{ids:?}");
    for code in warioland3::names::codes() {
        assert_eq!(ids.iter().filter(|&&i| i == *code).count(), 2, "{code}");
    }
    assert_eq!(ids.iter().filter(|&&i| i == "temple").count(), 1);
    for page in 0..15 {
        assert!(ids.contains(&format!("2c:77f9#{page}").as_str()), "{page}");
    }
    let unique: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), 70, "{unique:?}");
    // Each message has tiles, inside its area.
    for m in &all {
        assert!(m.cells.iter().flatten().any(Option::is_some), "{}", m.id);
    }
    let Some(dir) = std::env::var_os("RC_LANG_DIR") else {
        return;
    };
    let source = Dir(dir.into());
    for code in LANGUAGES {
        let Some(t) = source.translation(code) else {
            eprintln!("no {code}.txt");
            continue;
        };
        let mut missing: Vec<&str> = unique
            .iter()
            .copied()
            .filter(|id| t.get(id).is_none())
            .collect();
        missing.sort();
        let unknown: Vec<&str> = t.ids().filter(|id| !unique.contains(id)).collect();
        assert!(missing.is_empty(), "{code}: missing {missing:?}");
        assert!(unknown.is_empty(), "{code}: unknown {unknown:?}");
    }
}
