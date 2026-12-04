// SPDX-License-Identifier: MIT
//! The music read from the sound unit over a whole run, on the player's dump (in `orig/`, never
//! committed): `cargo test --release -p warioland3 --no-default-features --test music --
//! --ignored --nocapture`. Without `RC_INPUT` the title and the attract demo play;
//! `RC_INPUT=@session.txt RC_MUSIC_FRAMES=19000` replays a session (`tools/first-level-input`).
//!
//! Checked: the samples are the same with the register tap on; with the notes read, every
//! channel the instruments take over sounds on the chip only where a note of it is known (no
//! channel left silent that the original sounds in).

use rc_platform::{Host, Input, Picture};
use rc_runtime::hw::music::Event;
use rc_runtime::{Machine, NoBattery};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Heard {
    samples: Vec<i16>,
    events: Vec<Event>,
}

/// Plays the input of `RC_INPUT`, keeps the samples and the notes.
struct Listener {
    input: rc_platform::null::Null,
    channels: u8,
    heard: Rc<RefCell<Heard>>,
}

impl Host for Listener {
    fn frame(
        &mut self,
        picture: &Picture,
        tiles: Option<&rc_runtime::hw::tiles::TileFrame>,
        wide: Option<&rc_runtime::hw::wide::Wide>,
    ) -> Input {
        Input {
            fast_forward: false,
            ..self.input.frame(picture, tiles, wide)
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        self.heard.borrow_mut().samples.extend_from_slice(samples);
    }

    fn music_channels(&self) -> u8 {
        self.channels
    }

    fn music(&mut self, events: &[(usize, Event)]) {
        let mut h = self.heard.borrow_mut();
        h.events.extend(events.iter().map(|&(_, e)| e));
    }
}

fn machine(rom: &[u8], channels: u8) -> (Machine, Rc<RefCell<Heard>>) {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let host = Listener {
        input: rc_platform::null::Null::default(),
        channels,
        heard: heard.clone(),
    };
    let mut m = Machine::new(rom, 0x8000, Box::new(host), Box::new(NoBattery));
    m.surroundings = Some(Box::new(warioland3::wide::Levels::default()));
    (m, heard)
}

#[test]
#[ignore]
fn every_note_the_chip_leaves_to_instruments_is_read() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("{path} missing");
        return;
    };
    let frames: u64 = std::env::var("RC_MUSIC_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(3000);

    // The original, and with the tap on: the same samples.
    let (mut plain, plain_heard) = machine(&rom, 0);
    plain.run_interpreted_for(frames);
    let (mut tapped, tapped_heard) = machine(&rom, 0);
    tapped.bus.apu.set_tap(true);
    tapped.run_interpreted_for(frames);
    let writes = tapped.bus.apu.take_writes().len();
    assert!(writes > 1000, "{writes} writes");
    assert!(plain_heard.borrow().samples == tapped_heard.borrow().samples);

    // The notes read, frame by frame: where the chip is quiet for the instruments, a note.
    let (mut m, heard) = machine(&rom, 0b0111);
    let mut sounding = [false; 4];
    let mut seen = 0;
    let (mut muted_frames, mut unknown) = ([0u64; 3], [0u64; 3]);
    let mut ons = [0u64; 4];
    for _ in 0..frames {
        m.run_interpreted_for(1);
        let h = heard.borrow();
        for e in &h.events[seen..] {
            match *e {
                Event::On { ch, .. } => {
                    sounding[usize::from(ch)] = true;
                    ons[usize::from(ch)] += 1;
                }
                Event::Off { ch } => sounding[usize::from(ch)] = false,
                _ => {}
            }
        }
        seen = h.events.len();
        let mute = m.bus.apu.mute();
        for c in 0..3 {
            if mute & (1 << c) != 0 && m.bus.apu.volume(c) > 0 {
                muted_frames[c] += 1;
                if !sounding[c] {
                    unknown[c] += 1;
                }
            }
        }
    }
    eprintln!(
        "{frames} frames, {writes} register writes; notes by channel {ons:?}; frames a channel \
         was muted while it sounded {muted_frames:?}, of them without a note read {unknown:?}"
    );
    for c in 0..3 {
        assert!(ons[c] > 0, "no note on channel {}", c + 1);
        // A frame or two where the decoder's envelope (stepped from the trigger) runs ahead of
        // the chip's (stepped by the frame sequencer).
        assert!(
            unknown[c] * 50 <= muted_frames[c],
            "channel {}: {} of {} frames muted without a note",
            c + 1,
            unknown[c],
            muted_frames[c]
        );
    }
}
