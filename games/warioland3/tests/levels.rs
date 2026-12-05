// SPDX-License-Identifier: MIT
//! Every level against the wider view's surroundings (docs/RESEARCH.md, "Wider views"), on the
//! player's dump (in `orig/`, never committed):
//! `cargo test --release -p warioland3 --no-default-features --test levels -- --ignored --nocapture`.
//!
//! A run plays into the first level and saves; the save editor drops the game in progress and
//! sets the level; each level is entered from the map and walked through to the right. In every
//! level the screen's place in the level map must be found in most frames, every object
//! sprite read from the game's object table that lies on the screen must be in OAM as the
//! game put it there, and every cell of the screen read from the level map must be the one the
//! background shows (the view draws the map beyond the screen).

use rc_platform::{button, Host, Input, Picture};
use rc_runtime::bus::Bus;
use rc_runtime::hw::wide::Wide;
use rc_runtime::{Battery, Machine, Surroundings};
use std::cell::RefCell;
use std::rc::Rc;
use wl3save::Save;

const ROM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
);

struct Script {
    presses: Vec<(u64, u8, u64)>,
    frames: u64,
    /// From this frame on, frames with a level on screen and with the place found.
    count_from: u64,
    counts: Rc<RefCell<(u64, u64)>>,
    shot: Option<(u64, String)>,
}

impl Host for Script {
    fn frame(
        &mut self,
        picture: &Picture,
        _: Option<&rc_runtime::hw::tiles::TileFrame>,
        wide: Option<&Wide>,
    ) -> Input {
        self.frames += 1;
        let n = self.frames;
        if n >= self.count_from {
            let mut c = self.counts.borrow_mut();
            c.0 += 1;
            if wide.and_then(|w| w.origin).is_some() {
                c.1 += 1;
            }
        }
        if let (Some((at, path)), Some(w)) = (&self.shot, wide) {
            if *at == n {
                let px: Vec<[u8; 4]> = w
                    .pixels
                    .iter()
                    .map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                    .collect();
                let _ = std::fs::write(path, rc_platform::png::encode_rgba(w.width, w.height, &px));
            }
        }
        let _ = picture;
        let buttons = self
            .presses
            .iter()
            .filter(|&&(at, _, len)| n >= at && n < at + len)
            .fold(0, |b, &(_, x, _)| b | x);
        Input {
            buttons,
            quit: false,
            fast_forward: true,
            teleport: None,
            edit: None,
            ..Input::default()
        }
    }

    fn view(&self) -> Option<(usize, usize)> {
        Some((256, 144))
    }

    fn wide_objects(&self) -> bool {
        std::env::var_os("RC_WIDE_OBJECTS").is_some()
    }
}

struct Kept(Rc<RefCell<Option<Vec<u8>>>>);

impl Battery for Kept {
    fn load(&mut self) -> Option<Vec<u8>> {
        self.0.borrow().clone()
    }
    fn save(&mut self, data: &[u8]) {
        *self.0.borrow_mut() = Some(data.to_vec());
    }
}

/// The levels' surroundings, and the objects' sprites on the screen checked against OAM.
/// With RC_WIDE_OBJECTS, objects are made for the view too: (sprites, in OAM, objects made).
/// And the map's cells under the screen against the background's: (cells, the same).
struct Checked(
    warioland3::wide::Levels,
    Rc<RefCell<(u64, u64, u64)>>,
    Rc<RefCell<(u64, u64)>>,
);

impl Surroundings for Checked {
    fn origin(&mut self, bus: &Bus) -> Option<(i32, i32)> {
        let o = self.0.origin(bus);
        if let Some((wx, wy)) = o {
            // Each cell under the screen (its middle pixel) from the map and from the BG map.
            let p = &bus.ppu;
            let map = if p.lcdc & 8 != 0 { 0x1c00 } else { 0x1800 };
            let vram = bus.vram_banks();
            let mut c = self.2.borrow_mut();
            for cy in 0..18 {
                for cx in 0..20 {
                    let (px, py) = (cx * 8 + 4, cy * 8 + 4);
                    let Some(cell) =
                        self.0
                            .cell(bus, (wx + px).div_euclid(8), (wy + py).div_euclid(8))
                    else {
                        continue;
                    };
                    let (rx, ry) = (
                        (i32::from(p.scx) + px).div_euclid(8).rem_euclid(32),
                        (i32::from(p.scy) + py).div_euclid(8).rem_euclid(32),
                    );
                    let at = map + (ry * 32 + rx) as usize;
                    c.0 += 1;
                    if cell == (vram[at], vram[0x2000 + at]) {
                        c.1 += 1;
                    }
                }
            }
        }
        let oam = &bus.ppu.oam;
        let mut c = self.1.borrow_mut();
        for s in self.0.drawn_by_the_game() {
            // Wholly on the screen (8 × 16 objects).
            if !(0..=144 - 16).contains(&s.y) || !(0..=160 - 8).contains(&s.x) {
                continue;
            }
            c.0 += 1;
            if oam.chunks(4).any(|e| {
                (i32::from(e[0]) - 16, i32::from(e[1]) - 8, e[2], e[3])
                    == (s.y, s.x, s.tile, s.attr)
            }) {
                c.1 += 1;
            }
        }
        o
    }

    fn cell(&self, bus: &Bus, cx: i32, cy: i32) -> Option<(u8, u8)> {
        self.0.cell(bus, cx, cy)
    }

    fn sides(&self) -> Option<(i32, i32)> {
        self.0.sides()
    }

    fn objects_for_view(&mut self, bus: &mut Bus, beyond: (usize, usize)) {
        self.0.objects_for_view(bus, beyond);
        self.1.borrow_mut().2 = self.0.made();
    }
}

fn run(rom: &[u8], sram: Option<Vec<u8>>, script: Script, frames: u64) -> Option<Vec<u8>> {
    run_checked(
        rom,
        sram,
        script,
        frames,
        Default::default(),
        Default::default(),
    )
}

fn run_checked(
    rom: &[u8],
    sram: Option<Vec<u8>>,
    script: Script,
    frames: u64,
    sprites: Rc<RefCell<(u64, u64, u64)>>,
    cells: Rc<RefCell<(u64, u64)>>,
) -> Option<Vec<u8>> {
    let kept = Rc::new(RefCell::new(sram));
    let mut m = Machine::new(rom, 0x8000, Box::new(script), Box::new(Kept(kept.clone())));
    m.surroundings = Some(Box::new(Checked(Default::default(), sprites, cells)));
    m.run_interpreted_for(frames);
    m.save();
    let out = kept.borrow().clone();
    out
}

#[test]
#[ignore]
fn every_level_has_its_place_found() {
    let Ok(rom) = std::fs::read(ROM) else {
        eprintln!("{ROM} missing");
        return;
    };
    // Into the first level and "save" (as tools/first-level-input, then the pause menu).
    let mut p: Vec<(u64, u8, u64)> = (3000..=11700)
        .step_by(60)
        .map(|f| (f, button::A, 5))
        .collect();
    p.extend([
        (11800, button::START, 5),
        (12100, button::B, 5),
        (12400, button::DOWN, 120),
        (12700, button::LEFT, 120),
        (13000, button::RIGHT, 120),
        (13300, button::LEFT, 10),
        (13500, button::A, 5),
        (14200, button::START, 5),
        (14350, button::RIGHT, 5),
        (14450, button::A, 5),
    ]);
    let base = run(
        &rom,
        None,
        Script {
            presses: p,
            frames: 0,
            count_from: u64::MAX,
            counts: Default::default(),
            shot: None,
        },
        15000,
    )
    .expect("saved");
    let mut base = Save::new(base).unwrap();
    base.drop_game();
    let shots = std::env::var("RC_LEVEL_SHOTS").ok();
    // The frame shot (RC_LEVEL_SHOT_AT; the level begins near 5300, Wario walks right from 6000).
    let shot_at: u64 = std::env::var("RC_LEVEL_SHOT_AT")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(8000);
    let mut weak = Vec::new();
    let mut wrong_objects = Vec::new();
    let mut wrong_cells = Vec::new();
    let only: Option<usize> = std::env::var("RC_LEVEL").ok().and_then(|n| n.parse().ok());
    for level in (1..=wl3save::LEVELS).filter(|l| only.is_none_or(|o| o == *l)) {
        let mut s = base.clone();
        s.set_level(level).unwrap();
        // The title, CONTINUE onto the map, into the level, then right with jumps.
        let mut p: Vec<(u64, u8, u64)> = (300..=3600)
            .step_by(60)
            .map(|f| (f, button::A, 5))
            .collect();
        p.extend([
            (4400, button::A, 5),
            (5200, button::A, 5),
            (6000, button::RIGHT, 3000),
        ]);
        p.extend((6050..9000).step_by(90).map(|f| (f, button::A, 25)));
        let counts = Rc::new(RefCell::new((0, 0)));
        let sprites = Rc::new(RefCell::new((0, 0, 0)));
        let cells = Rc::new(RefCell::new((0, 0)));
        run_checked(
            &rom,
            Some(s.bytes),
            Script {
                presses: p,
                frames: 0,
                count_from: 6000,
                counts: counts.clone(),
                shot: shots
                    .as_ref()
                    .map(|d| (shot_at, format!("{d}/level{level:02}.png"))),
            },
            9000,
            sprites.clone(),
            cells.clone(),
        );
        let (all, found) = *counts.borrow();
        let share = found as f64 / all.max(1) as f64;
        let (drawn, in_oam, made) = *sprites.borrow();
        let (cells_all, cells_same) = *cells.borrow();
        eprintln!(
            "level {level:2}: the place found in {:5.1} % of {all} frames; \
             {in_oam} of {drawn} object sprites on the screen in OAM; {made} made for the view; \
             {cells_same} of {cells_all} cells the background's",
            share * 100.0
        );
        if cells_same != cells_all {
            wrong_cells.push(level);
        }
        if share < 0.8 {
            weak.push(level);
        }
        if in_oam != drawn {
            wrong_objects.push(level);
        }
    }
    assert!(
        weak.is_empty(),
        "levels where the place is not found: {weak:?}"
    );
    assert!(
        wrong_objects.is_empty(),
        "levels whose objects are not drawn as the game draws them: {wrong_objects:?}"
    );
    assert!(
        wrong_cells.is_empty(),
        "levels whose map gives other cells than the background shows: {wrong_cells:?}"
    );
}
