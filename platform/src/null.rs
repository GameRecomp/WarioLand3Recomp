// SPDX-License-Identifier: MIT
//! No window: frames are counted and kept, input comes from a script, nothing is paced. For
//! tests, CI and benchmarks.
//!
//! - `RC_SCREENSHOT=file.png@N[,file.png@M...]`: the picture of frame N as PNG.
//! - `RC_VIEW=WxH`: a view of W × H pixels around the picture, as `view` and `zoom` make it in
//!   the window (docs/PLAN.md M6c); screenshots show it.
//! - `RC_INPUT=N:buttons:frames,...`: from frame N hold `buttons` (any of `udlrabst`: up, down,
//!   left, right, A, B, Select, Start) for `frames` frames; `RC_INPUT=@file` reads the list from a
//!   file (as `RC_RECORD` writes it).

use crate::{button, Host, Input, Picture, SCREEN_H, SCREEN_W};

pub struct Null {
    /// Frames shown so far.
    pub frames: u64,
    /// Stop after this many frames (`RC_FRAMES`); 0: never.
    pub limit: u64,
    /// The last picture, for screenshots.
    pub last: Box<Picture>,
    shots: Vec<(u64, String)>,
    presses: Vec<(u64, u8, u64)>,
    /// `RC_VIEW=WxH`: a wider view (screenshots then show it).
    view: Option<(usize, usize)>,
}

fn parse_shots(s: &str) -> Vec<(u64, String)> {
    s.split(',')
        .filter_map(|e| {
            let (path, n) = e.rsplit_once('@')?;
            Some((n.parse().ok()?, path.to_string()))
        })
        .collect()
}

/// `RC_INPUT`'s presses (the window's too).
pub(crate) fn scripted_input() -> Vec<(u64, u8, u64)> {
    std::env::var("RC_INPUT")
        .map(|s| match s.strip_prefix('@') {
            Some(f) => std::fs::read_to_string(f).unwrap_or_default(),
            None => s,
        })
        .map(|s| parse_input(s.trim()))
        .unwrap_or_default()
}

/// The buttons the presses hold at frame `n`.
pub(crate) fn scripted_buttons(presses: &[(u64, u8, u64)], n: u64) -> u8 {
    presses
        .iter()
        .filter(|&&(at, _, len)| n >= at && n < at + len)
        .fold(0, |b, &(_, x, _)| b | x)
}

fn parse_input(s: &str) -> Vec<(u64, u8, u64)> {
    s.split(',')
        .filter_map(|e| {
            let mut it = e.split(':');
            let at = it.next()?.parse().ok()?;
            let mut b = 0;
            for ch in it.next()?.chars() {
                b |= match ch {
                    'u' => button::UP,
                    'd' => button::DOWN,
                    'l' => button::LEFT,
                    'r' => button::RIGHT,
                    'a' => button::A,
                    'b' => button::B,
                    's' => button::SELECT,
                    't' => button::START,
                    _ => 0,
                };
            }
            let len = it.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            Some((at, b, len))
        })
        .collect()
}

impl Default for Null {
    fn default() -> Null {
        Null {
            frames: 0,
            limit: 0,
            last: Box::new([0; SCREEN_W * SCREEN_H]),
            view: std::env::var("RC_VIEW").ok().and_then(|v| {
                let (w, h) = v.split_once('x')?;
                Some((w.parse().ok()?, h.parse().ok()?))
            }),
            shots: std::env::var("RC_SCREENSHOT")
                .map(|s| parse_shots(&s))
                .unwrap_or_default(),
            presses: scripted_input(),
        }
    }
}

impl Host for Null {
    fn frame(
        &mut self,
        picture: &Picture,
        _tiles: Option<&rc_hw::tiles::TileFrame>,
        wide: Option<&rc_hw::wide::Wide>,
    ) -> Input {
        self.frames += 1;
        self.last.copy_from_slice(picture);
        let n = self.frames;
        for (_, path) in self.shots.iter().filter(|(at, _)| *at == n) {
            let png = match wide {
                Some(w) => crate::png::encode_rgba(
                    w.width,
                    w.height,
                    &w.pixels
                        .iter()
                        .map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255])
                        .collect::<Vec<_>>(),
                ),
                None => crate::png::encode(picture),
            };
            if let Err(e) = std::fs::write(path, png) {
                eprintln!("RC_SCREENSHOT: {path}: {e}");
            }
        }
        let buttons = scripted_buttons(&self.presses, n);
        Input {
            buttons,
            quit: self.limit != 0 && self.frames >= self.limit,
            fast_forward: true,
        }
    }
    fn view(&self) -> Option<(usize, usize)> {
        self.view
    }

    /// `RC_WIDE_OBJECTS=1` with `RC_VIEW`.
    fn wide_objects(&self) -> bool {
        std::env::var_os("RC_WIDE_OBJECTS").is_some_and(|v| v == "1")
    }
}
