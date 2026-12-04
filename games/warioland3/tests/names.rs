// SPDX-License-Identifier: MIT
//! The map's level names against the outline font's table (`lines.txt`), on the player's dump
//! (in `orig/`, never committed): `cargo test --release -p warioland3 --no-default-features
//! --test names -- --ignored`. Every name picture, English (bank 37) and Japanese (bank 36), must
//! be read whole, so the map draws it from the font; and the developer menu has every level's
//! English name.

use rc_platform::text::{find, LineTable, GAME_LINES};
use rc_runtime::hw::tiles::{pack, TileFrame, TileKey};

const ROM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
);

/// The places of the name pictures that hold a name (the temple's and the 25 levels'); the
/// others are empty or another picture.
const NAMES: [usize; 26] = [
    0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 16, 17, 18, 19, 20, 21, 24, 25, 26, 27, 28, 29, 30,
];

/// A name picture (2 rows of 16 tiles) as a tile layer: colour 3 ink, the rest background.
fn picture(rom: &[u8], bank: usize, place: usize) -> TileFrame {
    let base = bank * 0x4000 + place * 0x200;
    let mut f = TileFrame::new(128, 16);
    f.clear();
    for t in 0..32 {
        let mut data = [0u8; 16];
        data.copy_from_slice(&rom[base + t * 16..base + t * 16 + 16]);
        let id = f.id(TileKey {
            data,
            colors: [0x00ff_ffff, 0x00ff_ffff, 0x0080_8080, 0],
            transparent: false,
        });
        for y in 0..8 {
            for x in 0..8 {
                f.bg[((t / 16) * 8 + y) * 128 + (t % 16) * 8 + x] = pack(id, x as u8, y as u8);
            }
        }
    }
    f
}

#[test]
#[ignore]
fn every_map_name_is_read_in_both_languages() {
    let Ok(rom) = std::fs::read(ROM) else {
        eprintln!("{ROM} missing");
        return;
    };
    let table = LineTable::parse(GAME_LINES);
    for bank in [36, 37] {
        for place in NAMES {
            let f = picture(&rom, bank, place);
            let found = find(&f, &table);
            // Every tile with ink is drawn from the font.
            let inked: std::collections::HashSet<(i32, i32)> = (0..f.bg.len())
                .filter(|&i| {
                    let (t, x, y) = rc_runtime::hw::tiles::unpack(f.bg[i]);
                    f.tiles[usize::from(t)].index(usize::from(x), usize::from(y)) == 3
                })
                .map(|i| ((i % 128) as i32 / 8 * 8, (i / 128) as i32 / 8 * 8))
                .collect();
            let read: std::collections::HashSet<(i32, i32)> =
                found.keys().map(|&(x, y, _)| (x, y)).collect();
            assert!(
                inked.is_subset(&read),
                "bank {bank}, picture {place}: {} of {} tiles read",
                read.len(),
                inked.len()
            );
        }
    }
    let names = warioland3::names::level_names(&rom);
    assert!(names.iter().all(|n| !n.is_empty()), "every level's name");
}
