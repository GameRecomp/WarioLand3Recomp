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

/// What `tiles = smooth` costs the CPU a frame, as the SDL shell does it (tiles with their
/// surroundings, made once and cached): `RC_INPUT=@session.txt RC_TILE_FRAMES=18400 cargo test
/// --release -p rc-runtime --test tiles -- --ignored smoothing_cost --nocapture`.
#[test]
#[ignore]
fn smoothing_cost() {
    use rc_platform::tiles::{layer_pixels, patch, patch_hash, quads, Mode, Textures};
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
    let frames: u32 = std::env::var("RC_TILE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(3000);
    let mut textures = Textures::new(Mode::Smooth, None, None);
    // RC_SMOOTH_FACTOR: the factor textures are made at (15: a 4K display).
    let factor = std::env::var("RC_SMOOTH_FACTOR")
        .ok()
        .and_then(|f| f.parse().ok())
        .unwrap_or(15);
    textures.set_factor(factor);
    let mut made = std::collections::HashSet::new();
    let (mut total, mut worst, mut worst_at, mut new_total, mut drawn) = (
        std::time::Duration::ZERO,
        std::time::Duration::ZERO,
        0,
        0usize,
        0u32,
    );
    for frame in 0..frames {
        m.run_interpreted_for(1);
        let tiles = m.bus.ppu.tiles.as_ref().unwrap();
        if !tiles.valid {
            continue;
        }
        let t0 = std::time::Instant::now();
        let mut missing = Vec::new();
        for layer in [&tiles.bg, &tiles.obj] {
            let pixels = layer_pixels(tiles, layer);
            for q in quads(layer, tiles.width) {
                let key = tiles.tiles[usize::from(q.tile)];
                let p = patch(&q, &pixels, tiles.width, &key.rgba());
                if made.insert((key, p.as_deref().map_or(0, patch_hash))) {
                    missing.push((key, p));
                }
            }
        }
        new_total += missing.len();
        std::hint::black_box(textures.make_many(&missing));
        let dt = t0.elapsed();
        total += dt;
        drawn += 1;
        if dt > worst {
            worst = dt;
            worst_at = frame;
        }
    }
    eprintln!(
        "smoothing at {factor}x: {:.0} us a frame on average, at most {:.1} ms (frame {worst_at}); {} textures made in {drawn} frames",
        total.as_secs_f64() * 1e6 / f64::from(drawn.max(1)),
        worst.as_secs_f64() * 1e3,
        new_total
    );
}
