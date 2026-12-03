// SPDX-License-Identifier: MIT
//! The wider view over a whole run, on the player's dump (in `orig/`, never committed):
//! `cargo test --release -p warioland3 --no-default-features --test wide -- --ignored --nocapture`.
//! Without `RC_INPUT` the game plays its attract demo (no level with a map: only the middle is
//! checked); `RC_INPUT=@session.txt RC_WIDE_FRAMES=18400` replays a session that plays a level, and
//! then the interpolation is checked too.

use rc_platform::{Host, Input, Picture};
use rc_runtime::hw::wide::{camera_step, step_offset, Wide};
use rc_runtime::{Machine, NoBattery};
use std::cell::RefCell;
use std::rc::Rc;

/// The margin the window keeps for interpolating (`MARGIN` in the SDL shell).
const MARGIN: usize = 8;

#[derive(Default)]
struct Stats {
    frames: u64,
    with_view: u64,
    with_origin: u64,
    steps: u64,
    /// Pixels compared and equal: the view at `t = 0` against the frame before.
    compared: u64,
    equal: u64,
    /// The view's middle differs from the picture: (frame, pixels).
    wrong_middle: Option<(u64, usize)>,
}

/// A 16:9 view with the interpolation's margin, and the checks on every frame.
struct Checker {
    input: rc_platform::null::Null,
    stats: Rc<RefCell<Stats>>,
    last: Option<Wide>,
}

/// The pixel the window shows at (`x`, `y`) of the part shown, the view moved by `offset`.
fn shown(w: &Wide, offset: (i32, i32), x: usize, y: usize) -> u32 {
    let vx = (MARGIN as i32 + offset.0 + x as i32) as usize;
    let vy = (MARGIN as i32 + offset.1 + y as i32) as usize;
    w.pixels[vy * w.width + vx]
}

impl Host for Checker {
    fn frame(
        &mut self,
        picture: &Picture,
        tiles: Option<&rc_runtime::hw::tiles::TileFrame>,
        wide: Option<&Wide>,
    ) -> Input {
        let mut s = self.stats.borrow_mut();
        s.frames += 1;
        if let Some(w) = wide {
            s.with_view += 1;
            // The middle is the picture, pixel for pixel.
            let mut wrong = 0;
            for y in 0..rc_runtime::hw::SCREEN_H {
                let row =
                    &w.pixels[(w.inner_y + y) * w.width + w.inner_x..][..rc_runtime::hw::SCREEN_W];
                let want = &picture[y * rc_runtime::hw::SCREEN_W..][..rc_runtime::hw::SCREEN_W];
                wrong += row.iter().zip(want).filter(|(a, b)| a != b).count();
            }
            if wrong != 0 && s.wrong_middle.is_none() {
                s.wrong_middle = Some((s.frames, wrong));
            }
            if w.origin.is_some() {
                s.with_origin += 1;
            }
            let last_origin = self.last.as_ref().and_then(|l| l.origin);
            if let Some(d) = camera_step(last_origin, w.origin, MARGIN as i32) {
                s.steps += 1;
                // At the frame's end the window shows the frame itself.
                assert_eq!(step_offset(d, 1.0), (0.0, 0.0));
                // At its start, where the camera was: the frame before as it was shown, but for
                // what moved or changed in the world meanwhile.
                let (ox, oy) = step_offset(d, 0.0);
                let offset = (ox as i32, oy as i32);
                let last = self.last.as_ref().unwrap();
                let (sw, sh) = (w.width - 2 * MARGIN, w.height - 2 * MARGIN);
                for y in 0..sh {
                    for x in 0..sw {
                        s.compared += 1;
                        if shown(w, offset, x, y) == shown(last, (0, 0), x, y) {
                            s.equal += 1;
                        }
                    }
                }
            }
            match &mut self.last {
                Some(l) if (l.width, l.height) == (w.width, w.height) => l.clone_from(w),
                slot => *slot = Some(w.clone()),
            }
        } else {
            self.last = None;
        }
        drop(s);
        self.input.frame(picture, tiles, None)
    }

    fn view(&self) -> Option<(usize, usize)> {
        let (w, h) = Wide::size_for(16.0 / 9.0, 1.0);
        Some((w + 2 * MARGIN, h + 2 * MARGIN))
    }
}

#[test]
#[ignore]
fn the_view_keeps_the_picture_and_interpolates_from_the_frame_before() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("{path} missing");
        return;
    };
    let frames: u64 = std::env::var("RC_WIDE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(6000);
    let stats = Rc::new(RefCell::new(Stats::default()));
    let host = Checker {
        input: rc_platform::null::Null::default(),
        stats: stats.clone(),
        last: None,
    };
    let mut m = Machine::new(&rom, 0x8000, Box::new(host), Box::new(NoBattery));
    m.surroundings = Some(Box::new(warioland3::wide::Levels::default()));
    m.run_interpreted_for(frames);
    let s = stats.borrow();
    let agree = s.equal as f64 / s.compared.max(1) as f64;
    eprintln!(
        "{} frames: {} with a view, {} with the world's place, {} camera steps; \
         at t = 0 {:.2} % of the pixels shown as in the frame before",
        s.frames,
        s.with_view,
        s.with_origin,
        s.steps,
        agree * 100.0
    );
    assert_eq!(
        s.wrong_middle, None,
        "(frame, pixels): the middle is not the picture"
    );
    assert_eq!(s.with_view, s.frames);
    if std::env::var_os("RC_INPUT").is_none() {
        return;
    }
    assert!(s.with_origin > frames / 10, "too few frames in a level");
    assert!(s.steps > 100, "too few camera steps");
    assert!(agree > 0.95, "the view at t = 0 is not the frame before");
}
