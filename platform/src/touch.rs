// SPDX-License-Identifier: MIT
//! The on-screen pad: where its controls are for an output of a given size, and which buttons
//! the fingers press. Independent of SDL, so it can be tested (and used by the browser's player).

use crate::button;

/// A control: a circle in output pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    /// The buttons it presses (the pad: all four directions, decided by the angle).
    pub buttons: u8,
}

pub const PAD: u8 = button::UP | button::DOWN | button::LEFT | button::RIGHT;

/// The controls for an output of `w` × `h` pixels: the pad at the bottom left, A and B at the
/// bottom right, Select and Start between them.
pub fn layout(w: f32, h: f32) -> [Control; 5] {
    let u = h.min(w) / 8.0;
    [
        Control {
            x: 2.0 * u,
            y: h - 2.2 * u,
            r: 1.5 * u,
            buttons: PAD,
        },
        Control {
            x: w - 1.3 * u,
            y: h - 3.0 * u,
            r: 0.75 * u,
            buttons: button::A,
        },
        Control {
            x: w - 3.0 * u,
            y: h - 1.8 * u,
            r: 0.75 * u,
            buttons: button::B,
        },
        Control {
            x: w / 2.0 - 1.0 * u,
            y: h - 0.6 * u,
            r: 0.45 * u,
            buttons: button::SELECT,
        },
        Control {
            x: w / 2.0 + 1.0 * u,
            y: h - 0.6 * u,
            r: 0.45 * u,
            buttons: button::START,
        },
    ]
}

/// The settings menu's button, in the top right corner (as TechnoMageRecomp's pause button: a
/// phone has no keys for F1, and iOS no back button). It presses no Game Boy button.
pub fn menu_button(w: f32, h: f32) -> Control {
    let u = h.min(w) / 8.0;
    Control {
        x: w - 1.2 * u,
        y: 1.2 * u,
        r: 0.5 * u,
        buttons: 0,
    }
}

/// The rewind button, in the top left corner (with the setting `rewind`): held, the game goes
/// back. It presses no Game Boy button.
pub fn rewind_button(w: f32, h: f32) -> Control {
    let u = h.min(w) / 8.0;
    Control {
        x: 1.2 * u,
        y: 1.2 * u,
        r: 0.5 * u,
        buttons: 0,
    }
}

/// The rewind button's two triangles pointing left: (tip, back) in the button's radii from its
/// middle; each 0.7 high.
pub const REWIND_ARROWS: [(f32, f32); 2] = [(-0.5, 0.0), (0.0, 0.5)];

/// Whether a finger at (x, y) is on control `c` (a little larger to the touch than drawn).
pub fn hits(c: &Control, x: f32, y: f32) -> bool {
    let (dx, dy) = (x - c.x, y - c.y);
    (dx * dx + dy * dy).sqrt() <= c.r * 1.2
}

/// The buttons a finger at (x, y) presses. The pad has eight directions; its radius is a little
/// larger to the touch than drawn, so a thumb sliding off its rim keeps walking.
pub fn press(controls: &[Control], x: f32, y: f32) -> u8 {
    for c in controls {
        let (dx, dy) = (x - c.x, y - c.y);
        let d = (dx * dx + dy * dy).sqrt();
        if c.buttons == PAD {
            if d <= c.r * 1.4 && d >= c.r * 0.2 {
                let a = dy.atan2(dx).to_degrees(); // 0 right, 90 down
                let mut b = 0;
                if (-67.5..=67.5).contains(&a) {
                    b |= button::RIGHT;
                }
                if !(-112.5..=112.5).contains(&a) {
                    b |= button::LEFT;
                }
                if (22.5..=157.5).contains(&a) {
                    b |= button::DOWN;
                }
                if (-157.5..=-22.5).contains(&a) {
                    b |= button::UP;
                }
                return b;
            }
        } else if d <= c.r * 1.2 {
            return c.buttons;
        }
    }
    0
}

/// What the on-screen pad does for the settings menu, from its buttons before and now: whether
/// the menu opens or closes (Start and Select together, one of them just pressed), and the
/// presses that work it while it is open (A confirms, B goes back).
pub fn menu_presses(last: u8, now: u8, open: bool) -> (bool, Vec<crate::menu::Press>) {
    use crate::menu::Press;
    let new = now & !last;
    let both = button::START | button::SELECT;
    if now & both == both && new & both != 0 {
        return (true, Vec::new());
    }
    if !open {
        return (false, Vec::new());
    }
    let presses = [
        (button::UP, Press::Up),
        (button::DOWN, Press::Down),
        (button::LEFT, Press::Left),
        (button::RIGHT, Press::Right),
        (button::A, Press::Confirm),
        (button::B, Press::Back),
    ]
    .into_iter()
    .filter(|(bit, _)| new & bit != 0)
    .map(|(_, p)| p)
    .collect();
    (false, presses)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_button_is_apart_from_the_pad() {
        let (w, h) = (2400.0, 1080.0);
        let m = menu_button(w, h);
        assert!(hits(&m, m.x, m.y) && !hits(&m, w / 2.0, h / 2.0));
        // No other control there, and it presses no button.
        assert_eq!(press(&layout(w, h), m.x, m.y), 0);
        for c in layout(w, h) {
            let d = ((c.x - m.x).powi(2) + (c.y - m.y).powi(2)).sqrt();
            assert!(d > (c.r + m.r) * 1.2, "{c:?}");
        }
    }

    #[test]
    fn the_rewind_button_is_apart_from_the_others() {
        for (w, h) in [(2400.0, 1080.0), (1080.0, 2400.0), (1600.0, 900.0)] {
            let r = rewind_button(w, h);
            assert!(r.x < w / 4.0 && r.y < h / 4.0, "top left");
            assert_eq!(press(&layout(w, h), r.x, r.y), 0);
            let mut others = layout(w, h).to_vec();
            others.push(menu_button(w, h));
            for c in others {
                let d = ((c.x - r.x).powi(2) + (c.y - r.y).powi(2)).sqrt();
                assert!(d > (c.r + r.r) * 1.2, "{c:?}");
            }
        }
    }

    #[test]
    fn start_and_select_open_the_menu_and_the_pad_works_it() {
        use crate::menu::Press;
        let (s, t) = (button::START, button::SELECT);
        assert_eq!(menu_presses(0, s, false), (false, vec![]));
        assert_eq!(menu_presses(s, s | t, false), (true, vec![]));
        assert_eq!(menu_presses(0, s | t, false), (true, vec![]));
        // Held on: nothing more.
        assert_eq!(menu_presses(s | t, s | t, true), (false, vec![]));
        assert_eq!(
            menu_presses(0, button::DOWN, true),
            (false, vec![Press::Down])
        );
        assert_eq!(
            menu_presses(button::DOWN, button::DOWN, true),
            (false, vec![])
        );
        assert_eq!(
            menu_presses(0, button::A, true),
            (false, vec![Press::Confirm])
        );
        assert_eq!(menu_presses(0, button::B, true), (false, vec![Press::Back]));
        assert_eq!(menu_presses(0, button::A, false), (false, vec![]));
        assert_eq!(menu_presses(s | t, 0, true), (false, vec![]));
    }

    #[test]
    fn the_pad_has_eight_directions() {
        let l = layout(1600.0, 900.0);
        let p = l[0];
        assert_eq!(press(&l, p.x + p.r * 0.8, p.y), button::RIGHT);
        assert_eq!(press(&l, p.x, p.y - p.r * 0.8), button::UP);
        let d = p.r * 0.6;
        assert_eq!(press(&l, p.x + d, p.y + d), button::RIGHT | button::DOWN);
        assert_eq!(press(&l, p.x, p.y), 0);
        assert_eq!(press(&l, l[1].x, l[1].y), button::A);
        assert_eq!(press(&l, 800.0, 100.0), 0);
    }
}
