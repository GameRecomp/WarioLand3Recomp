// SPDX-License-Identifier: MIT
//! No window: frames are counted and kept, input comes from a script (`RC_INPUT`, M1), nothing is
//! paced. For tests, CI and benchmarks.

use crate::{Host, Input, Picture, SCREEN_H, SCREEN_W};

pub struct Null {
    /// Frames shown so far.
    pub frames: u64,
    /// Stop after this many frames (`RC_FRAMES`); 0: never.
    pub limit: u64,
    /// The last picture, for screenshots.
    pub last: Box<Picture>,
}

impl Default for Null {
    fn default() -> Null {
        Null {
            frames: 0,
            limit: 0,
            last: Box::new([0; SCREEN_W * SCREEN_H]),
        }
    }
}

impl Host for Null {
    fn frame(&mut self, picture: &Picture) -> Input {
        self.frames += 1;
        self.last.copy_from_slice(picture);
        Input {
            quit: self.limit != 0 && self.frames >= self.limit,
            ..Input::default()
        }
    }
}
