// SPDX-License-Identifier: MIT
//! Rumble (the setting `rumble`, docs/PLAN.md): when the game plays the sound of something that
//! hits hard, the host rumbles.
//!
//! The game asks for a sound effect by calling a bank-0 stub (`00:3f0c`) with the effect's
//! number in BC; the stub calls `00:3f62`, which pushes AF and calls `00:3f4e`, which maps the
//! sound engine's bank 0x0C. As the bank is written, the stack holds `0x3f6f` (back into
//! `3f62`), AF, and the stub's return address `0x3f0f`. The runtime watches for that
//! ([`rc_runtime::bus::CallWatch`]) in every back end. The numbers below were
//! told apart by their frames in a session through the first level (docs/RESEARCH.md, "The
//! sound engine").

use rc_platform::Rumble;
use rc_runtime::bus::{CallWatch, WatchedCall};

/// The sound engine's bank, and the stack as the effect stub maps it.
const SOUND_BANK: u8 = 0x0c;
const EFFECT_STACK: [(u16, u16); 2] = [(0, 0x3f6f), (4, 0x3f0f)];

/// The effects that rumble: number, (low motor, high motor, milliseconds), what it is.
const EFFECTS: [(u16, (f32, f32, u32), &str); 9] = [
    (0x014a, (1.0, 0.45, 140), "a ground pound lands"),
    (
        0x0117,
        (0.8, 0.5, 100),
        "an attack hits an enemy (a charge, a roll)",
    ),
    (0x011a, (0.9, 0.7, 200), "Wario hurt"),
    (
        0x0140,
        (0.8, 0.6, 180),
        "Wario hit and changed (a spider's sting)",
    ),
    (0x0113, (0.6, 0.6, 110), "a charge runs into a spear"),
    (0x0107, (0.55, 0.4, 100), "Wario knocked back by an enemy"),
    (0x0105, (0.45, 0.35, 60), "a block smashed"),
    (0x0114, (0.25, 0.3, 50), "a jump onto an enemy"),
    (0x0131, (0.15, 0.5, 120), "a music coin"),
];

/// The frames an effect waits before it rumbles again (the game repeats some, as the knock-back
/// bounces).
const AGAIN_AFTER: u64 = 24;

/// What rumbled when.
#[derive(Debug, Default)]
pub struct Rumbler {
    frame: u64,
    last: [u64; EFFECTS.len()],
}

/// The calls the runtime watches for [`Rumbler::frame`].
pub fn calls_to_watch() -> CallWatch {
    CallWatch {
        bank: SOUND_BANK,
        calls: vec![EFFECT_STACK.to_vec()],
        seen: Vec::new(),
    }
}

impl Rumbler {
    /// The rumble for the effects the game asked for in the last frame.
    pub fn frame(&mut self, calls: &[WatchedCall]) -> Option<Rumble> {
        self.frame += 1;
        let mut out: Option<Rumble> = None;
        for call in calls.iter().filter(|c| c.call == 0) {
            let Some(i) = EFFECTS.iter().position(|e| e.0 == call.bc) else {
                continue;
            };
            if self.last[i] != 0 && self.frame - self.last[i] < AGAIN_AFTER {
                continue;
            }
            self.last[i] = self.frame;
            let (low, high, ms) = EFFECTS[i].1;
            let r = Rumble { low, high, ms };
            out = Some(out.map_or(r, |o| o.max(r)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn effect(bc: u16) -> WatchedCall {
        WatchedCall {
            call: 0,
            bc,
            de: 0,
            hl: 0,
        }
    }

    #[test]
    fn hits_rumble_steps_do_not_and_repeats_wait() {
        let mut r = Rumbler::default();
        // A footstep and a jump: nothing.
        assert_eq!(r.frame(&[effect(0x0104), effect(0x0101)]), None);
        // A ground pound and a block in one frame: the stronger of each.
        let both = r.frame(&[effect(0x0105), effect(0x014a)]).unwrap();
        assert_eq!((both.low, both.ms), (1.0, 140));
        // The knock-back's bounces: once, then again only after a while.
        assert!(r.frame(&[effect(0x0107)]).is_some());
        for _ in 0..AGAIN_AFTER - 2 {
            assert_eq!(r.frame(&[]), None);
        }
        assert_eq!(r.frame(&[effect(0x0107)]), None);
        assert!(r.frame(&[effect(0x0107)]).is_some());
        // Another call watched: nothing.
        let other = WatchedCall {
            call: 1,
            ..effect(0x014a)
        };
        assert_eq!(r.frame(&[other]), None);
    }
}
