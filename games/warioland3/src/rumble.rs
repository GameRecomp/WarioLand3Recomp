// SPDX-License-Identifier: MIT
//! Rumble (the setting `rumble`, docs/PLAN.md): the host rumbles when something hits hard, and
//! pulses while Wario is in a state that hurts (burning, stung, shocked).
//!
//! **Impacts** by the game's sound effects: the game asks for one by calling a bank-0 stub
//! (`00:3f0c`) with the effect's number in BC; the stub calls `00:3f62`, which pushes AF and calls
//! `00:3f4e`, which maps the sound engine's bank 0x0C. As the bank is written, the stack holds
//! `0x3f6f` (back into `3f62`), AF, and the stub's return address `0x3f0f`. The runtime watches
//! for that ([`rc_runtime::bus::CallWatch`]) in every back end.
//!
//! **States** from WRAM each frame in a level: Wario's form at 0xCA94 (0 himself, 1 stung,
//! 2 burning), and 0xC04E (a byte of his colours), 0xFF on the frames a shock flashes him white. The numbers and bytes were
//! told apart in a session through the first level (docs/RESEARCH.md, "The sound engine" and
//! "Wario's state").

use rc_platform::Rumble;
use rc_runtime::bus::{Bus, CallWatch, WatchedCall};

/// The sound engine's bank, and the stack as the effect stub maps it.
const SOUND_BANK: u8 = 0x0c;
const EFFECT_STACK: [(u16, u16); 2] = [(0, 0x3f6f), (4, 0x3f0f)];

/// The effects that rumble: number, (low motor, high motor, milliseconds), what it is. Not the
/// charge's start (0x0103, its steps 0x0107): only what it hits.
const EFFECTS: [(u16, (f32, f32, u32), &str); 8] = [
    (0x014a, (1.0, 0.45, 140), "a ground pound lands"),
    (0x0117, (0.8, 0.5, 100), "a charge or roll hits an enemy"),
    (0x011a, (0.9, 0.7, 200), "Wario hurt"),
    (0x0140, (0.8, 0.6, 180), "Wario stung"),
    (0x0113, (0.7, 0.7, 140), "a charge into a spear: a shock"),
    (0x0105, (0.45, 0.35, 60), "a block smashed"),
    (0x0114, (0.25, 0.3, 50), "a jump onto an enemy"),
    (0x0131, (0.15, 0.5, 120), "a music coin"),
];

/// The frames an effect waits before it rumbles again.
const AGAIN_AFTER: u64 = 24;

/// Wario's form (0xCA94) and the shock's flash (0xC04E).
const FORM: usize = 0x0a94;
const FLASH: usize = 0x004e;
const STUNG: u8 = 1;
const BURNING: u8 = 2;

/// Wario's state in a frame, as the rumble reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wario {
    pub form: u8,
    pub flash: bool,
}

/// Wario's state now (only meaningful in a level).
pub fn wario(bus: &Bus) -> Wario {
    let w = bus.wram_banks();
    Wario {
        form: w[FORM],
        flash: w[FLASH] == 0xff,
    }
}

/// What rumbled when.
#[derive(Debug, Default)]
pub struct Rumbler {
    frame: u64,
    last: [u64; EFFECTS.len()],
    /// Wario's state the frame before (none: not in a level), and since when his form is.
    before: Option<Wario>,
    form_since: u64,
}

/// The calls the runtime watches for [`Rumbler::frame`].
pub fn calls_to_watch() -> CallWatch {
    CallWatch {
        bank: SOUND_BANK,
        calls: vec![EFFECT_STACK.to_vec()],
        seen: Vec::new(),
    }
}

fn rumble(low: f32, high: f32, ms: u32) -> Rumble {
    Rumble { low, high, ms }
}

impl Rumbler {
    /// The rumble for the last frame: the effects the game asked for, and Wario's state (`None`
    /// outside a level).
    pub fn frame(&mut self, calls: &[WatchedCall], wario: Option<Wario>) -> Option<Rumble> {
        self.frame += 1;
        let mut out: Option<Rumble> = None;
        let mut add = |r: Rumble| out = Some(out.map_or(r, |o| o.max(r)));
        for call in calls.iter().filter(|c| c.call == 0) {
            let Some(i) = EFFECTS.iter().position(|e| e.0 == call.bc) else {
                continue;
            };
            if self.last[i] != 0 && self.frame - self.last[i] < AGAIN_AFTER {
                continue;
            }
            self.last[i] = self.frame;
            let (low, high, ms) = EFFECTS[i].1;
            add(rumble(low, high, ms));
        }
        let before = std::mem::replace(&mut self.before, wario);
        if let (Some(now), Some(before)) = (wario, before) {
            if now.form != before.form {
                self.form_since = self.frame;
                if before.form == 0 {
                    // Changed: a jolt.
                    add(rumble(0.7, 0.5, 150));
                } else if now.form == 0 {
                    // Himself again: a light one.
                    add(rumble(0.25, 0.35, 80));
                }
            }
            let t = self.frame - self.form_since;
            match now.form {
                // Flames flickering: a pulse every 16 frames, a weaker one between.
                BURNING if t.is_multiple_of(16) => add(rumble(0.4, 0.6, 70)),
                BURNING if t % 16 == 8 => add(rumble(0.12, 0.4, 40)),
                // Stung: a buzz every 12 frames.
                STUNG if t.is_multiple_of(12) => add(rumble(0.15, 0.5, 50)),
                _ => {}
            }
            // A shock's flashes: a twitch each.
            if now.flash && !before.flash {
                add(rumble(0.45, 0.8, 60));
            }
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

    const HIMSELF: Option<Wario> = Some(Wario {
        form: 0,
        flash: false,
    });

    #[test]
    fn impacts_rumble_a_charge_steps_and_repeats_do_not() {
        let mut r = Rumbler::default();
        // A step, a jump, a charge starting and its steps: nothing.
        for bc in [0x0104, 0x0101, 0x0103, 0x0107] {
            assert_eq!(r.frame(&[effect(bc)], HIMSELF), None, "{bc:04x}");
        }
        // A ground pound and a block in one frame: the stronger of each.
        let both = r.frame(&[effect(0x0105), effect(0x014a)], HIMSELF).unwrap();
        assert_eq!((both.low, both.ms), (1.0, 140));
        // Blocks smashed one after another: again only after a while.
        assert!(r.frame(&[effect(0x0105)], HIMSELF).is_none());
        for _ in 0..AGAIN_AFTER - 2 {
            assert_eq!(r.frame(&[], HIMSELF), None);
        }
        assert!(r.frame(&[effect(0x0105)], HIMSELF).is_some());
        // Another call watched: nothing.
        let other = WatchedCall {
            call: 1,
            ..effect(0x014a)
        };
        assert_eq!(r.frame(&[other], HIMSELF), None);
    }

    #[test]
    fn burning_pulses_until_wario_is_himself_again() {
        let mut r = Rumbler::default();
        r.frame(&[], HIMSELF);
        let burning = Some(Wario {
            form: BURNING,
            flash: false,
        });
        let pulses: Vec<bool> = (0..64).map(|_| r.frame(&[], burning).is_some()).collect();
        // A jolt as he catches fire, then two pulses every 16 frames.
        assert!(pulses[0]);
        assert_eq!(pulses.iter().filter(|&&p| p).count(), 8);
        // Himself again: one light rumble, then quiet.
        assert!(r.frame(&[], HIMSELF).is_some_and(|x| x.ms == 80));
        assert!((0..40).all(|_| r.frame(&[], HIMSELF).is_none()));
        // Outside a level: nothing from the state.
        assert!(r.frame(&[], None).is_none());
        assert!(r.frame(&[], burning).is_none());
    }

    #[test]
    fn a_shock_twitches_at_each_flash() {
        let mut r = Rumbler::default();
        r.frame(&[], HIMSELF);
        let mut twitches = 0;
        for f in 0..32 {
            let flash = Some(Wario {
                form: 0,
                flash: f % 8 < 3,
            });
            if r.frame(&[], flash).is_some() {
                twitches += 1;
            }
        }
        assert_eq!(twitches, 4);
    }
}
