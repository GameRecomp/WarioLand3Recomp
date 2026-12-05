// SPDX-License-Identifier: MIT
//! The editor's saves in the game, on the player's dump (in `orig/`, never committed):
//! `cargo test --release -p warioland3-save --test in_game -- --ignored --nocapture`.
//!
//! A run plays into the first level and saves from the pause menu; the save is edited; a second
//! run loads it with CONTINUE. The game must take every record (it clears one whose sum is
//! wrong) and have the edited values in its memory. `RC_SAVE_SHOTS=dir` writes the pause screen
//! of the loaded game, to look at.

use rc_platform::{button, Host, Input, Picture};
use rc_runtime::{Battery, Machine};
use std::cell::RefCell;
use std::rc::Rc;
use wl3save::{json, Chests, Save};

const ROM: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
);

/// Buttons by frame: (from, buttons, frames).
struct Script {
    presses: Vec<(u64, u8, u64)>,
    frames: u64,
    shots: Vec<(u64, String)>,
}

impl Host for Script {
    fn frame(
        &mut self,
        picture: &Picture,
        _: Option<&rc_runtime::hw::tiles::TileFrame>,
        _: Option<&rc_runtime::hw::wide::Wide>,
    ) -> Input {
        self.frames += 1;
        let n = self.frames;
        for (_, path) in self.shots.iter().filter(|(at, _)| *at == n) {
            let _ = std::fs::write(path, rc_platform::png::encode(picture));
        }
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
}

/// The cartridge RAM, kept where the test can read it.
struct Kept(Rc<RefCell<Option<Vec<u8>>>>);

impl Battery for Kept {
    fn load(&mut self) -> Option<Vec<u8>> {
        self.0.borrow().clone()
    }
    fn save(&mut self, data: &[u8]) {
        *self.0.borrow_mut() = Some(data.to_vec());
    }
}

/// From power-on into the first level (as `tools/first-level-input`), then "save" in the pause
/// menu.
fn into_the_first_level_and_save() -> Vec<(u64, u8, u64)> {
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
        // Pause, "save" (right of "return"), confirm.
        (14200, button::START, 5),
        (14350, button::RIGHT, 5),
        (14450, button::A, 5),
    ]);
    p
}

fn run(
    rom: &[u8],
    sram: Option<Vec<u8>>,
    script: Script,
    frames: u64,
) -> (Machine, Option<Vec<u8>>) {
    let kept = Rc::new(RefCell::new(sram));
    let mut m = Machine::new(rom, 0x8000, Box::new(script), Box::new(Kept(kept.clone())));
    m.run_interpreted_for(frames);
    m.save();
    let out = kept.borrow().clone();
    (m, out)
}

#[test]
#[ignore]
fn an_edited_save_loads_with_its_values() {
    let Ok(rom) = std::fs::read(ROM) else {
        eprintln!("{ROM} missing");
        return;
    };
    let chests = Chests::from_rom(&rom).expect("the chests' table");
    let (_, saved) = run(
        &rom,
        None,
        Script {
            presses: into_the_first_level_and_save(),
            frames: 0,
            shots: Vec::new(),
        },
        15000,
    );
    let mut save = Save::new(saved.expect("the game saved")).unwrap();
    assert!(save.has_game(), "a game in progress was saved");
    for c in save.copies() {
        assert!(c.valid(), "{} as the game wrote it", c.copy.name);
    }
    let fresh = save.clone();

    // The edits.
    let red = chests.treasure(1, "red").unwrap();
    let blue = chests.treasure(1, "blue").unwrap();
    let elsewhere = chests.treasure(25, "green").unwrap();
    save.set_coins(123).unwrap();
    save.set_treasure(red, true).unwrap();
    save.set_treasure(blue, true).unwrap();
    save.set_treasure(elsewhere, true).unwrap();
    save.set_best_time(3, Some((2, 34))).unwrap();
    save.set_golf(2, Some(40)).unwrap();
    save.set_music_coins(1, true).unwrap();
    save.set_night(true).unwrap();
    save.set_cleared(true).unwrap();
    assert!(save != fresh);

    // Loaded: the title, CONTINUE, into the level; then the pause screen.
    let load = |bytes: Vec<u8>, shots: Vec<(u64, String)>| {
        let mut presses: Vec<(u64, u8, u64)> = (300..=3600)
            .step_by(60)
            .map(|f| (f, button::A, 5))
            .collect();
        presses.push((4200, button::START, 5));
        let script = Script {
            presses,
            frames: 0,
            shots,
        };
        let (m, after) = run(&rom, Some(bytes), script, 4500);
        (m, Save::new(after.unwrap()).unwrap())
    };
    let shots = std::env::var("RC_SAVE_SHOTS")
        .map(|d| {
            vec![
                (2500, format!("{d}/title.png")),
                (4000, format!("{d}/level.png")),
                (4400, format!("{d}/pause.png")),
            ]
        })
        .unwrap_or_default();
    let (m, after) = load(save.bytes.clone(), shots);
    let (_, plain) = load(fresh.bytes.clone(), Vec::new());
    // The same save through the JSON file the shell keeps: the game cannot tell them apart.
    let text = json::to_json(&save, &json::Extra::default());
    if let Ok(d) = std::env::var("RC_SAVE_SHOTS") {
        let _ = std::fs::write(format!("{d}/save.json"), &text);
    }
    let (via, _) = json::from_json(&text).unwrap();
    let (m_json, after_json) = load(via.bytes, Vec::new());
    assert!(
        m_json.bus.wram_banks() == m.bus.wram_banks(),
        "the game's memory, loaded from JSON"
    );
    assert_eq!(
        json::File::from_save(&after_json),
        json::File::from_save(&after),
        "the game's next save"
    );
    // Its own saves too, before and after continuing (copies A and B cleared).
    for (name, s) in [("saved", &fresh), ("continued", &after)] {
        let f = json::File::from_save(s);
        assert_eq!(json::File::from_save(&f.to_save().unwrap()), f);
        eprintln!("{name}: other {:?}", f.other);
        for (k, v) in [("progress", &f.progress), ("game", &f.game)] {
            eprintln!("{name}: {k} raw {:?}", v.as_ref().map(|r| &r.raw));
        }
    }
    // The game kept every record it keeps with an unedited save (a wrong sum would have
    // cleared it). Continuing clears the magic of game copies A and B by itself.
    let state = |s: &Save| -> Vec<(bool, bool)> {
        s.copies().iter().map(|c| (c.present, c.valid())).collect()
    };
    assert_eq!(state(&after), state(&plain), "records after loading");
    for c in after.copies().iter().filter(|c| c.present) {
        assert!(c.valid(), "{} after loading", c.copy.name);
    }
    // And has the values in its memory.
    let w = m.bus.wram_banks();
    assert_eq!((w[0x0a04], w[0x0a05]), (0x01, 0x23), "coins");
    let bit = |n: usize| w[0x2000 + n / 8] & (1 << (n % 8)) != 0;
    assert!(bit(red) && bit(blue) && bit(elsewhere), "treasures");
    assert!(!bit(chests.treasure(1, "grey").unwrap()));
    assert_eq!(
        (w[0x0a07 + 4], w[0x0a08 + 4]),
        (0x02, 0x34),
        "level 3's time"
    );
    assert_eq!(w[0x0a43], 40, "golf course 2");
    assert_eq!(w[0x0a3e] & 1, 1, "level 1's musical coins");
    assert_eq!(w[0x2000 + 0x0f], 1, "in level 1");
    assert_eq!(w[0x0a3b] & 0x10, 0x10, "night");
    assert_eq!(w[0x0a3d] & 2, 2, "beaten");
}
