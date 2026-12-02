// SPDX-License-Identifier: MIT
//! The tile layer against the plain picture, on the player's dump (in `orig/`, never committed):
//! `cargo test -p rc-runtime --test tiles -- --ignored`.

use rc_platform::tiles::{compose, Texture};
use rc_runtime::{Machine, NoBattery};

#[test]
#[ignore]
fn every_frame_composed_from_tiles_is_the_picture() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("{path} missing");
        return;
    };
    let mut m = Machine::new(
        &rom,
        0x8000,
        Box::new(rc_platform::null::Null::default()),
        Box::new(NoBattery),
    );
    m.bus.ppu.set_tile_layer(true);
    let plain = |k: &rc_runtime::hw::tiles::TileKey| Texture {
        size: 8,
        pixels: k.rgba().to_vec(),
    };
    let mut checked = 0;
    let frames: u32 = std::env::var("RC_TILE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(3000);
    for frame in 0..frames {
        m.run_interpreted_for(1);
        let tiles = m.bus.ppu.tiles.as_ref().unwrap();
        if !tiles.valid {
            continue;
        }
        let composed = compose(tiles, &plain);
        let picture = &m.bus.ppu.picture[..];
        let wrong = composed.iter().zip(picture).filter(|(a, b)| a != b).count();
        assert_eq!(wrong, 0, "frame {frame}: {wrong} pixels differ");
        checked += 1;
    }
    assert!(checked > 1000, "{checked} frames had a tile layer");
}
