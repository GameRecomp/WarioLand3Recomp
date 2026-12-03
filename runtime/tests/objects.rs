// SPDX-License-Identifier: MIT
//! The picture made again from the background and the objects (objects interpolated, M6c) against
//! the PPU's, on the player's dump (in `orig/`, never committed):
//! `RC_INPUT=@file RC_OBJ_FRAMES=N cargo test --release -p rc-runtime --test objects -- --ignored`.

use rc_runtime::hw::objects::Objects;
use rc_runtime::{Machine, NoBattery};

#[test]
#[ignore]
fn every_frame_composed_again_is_the_picture() {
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
    m.bus.ppu.set_under(true);
    let frames: u32 = std::env::var("RC_OBJ_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(3000);
    let mut out = vec![0u32; 160 * 144];
    let (mut checked, mut wrong_frames, mut first) = (0, 0, None);
    for frame in 0..frames {
        m.run_interpreted_for(1);
        if !m.bus.ppu.on() {
            continue;
        }
        let o = Objects::capture(&m.bus.ppu, m.bus.vram_banks()).unwrap();
        o.compose(&[(0, 0); 40], &mut out);
        let wrong = out
            .iter()
            .zip(m.bus.ppu.picture.iter())
            .filter(|(a, b)| a != b)
            .count();
        if wrong != 0 {
            wrong_frames += 1;
            first.get_or_insert((frame, wrong));
        }
        checked += 1;
    }
    eprintln!("{checked} frames, {wrong_frames} differ (first: {first:?})");
    assert_eq!(first, None, "(frame, pixels)");
    assert!(checked > 1000);
}
