// SPDX-License-Identifier: MIT
//! The Game Boy Color's hardware besides the CPU and the memory map, driven lazily by the
//! runtime's clock (docs/ARCHITECTURE.md, "Hardware"): every unit runs from one event to the next
//! when the runtime catches it up, never dot by dot.
//!
//! | Module | Job |
//! |--------|-----|
//! | [`ppu`] | Modes and timing, STAT and LYC, BG, window and objects with CGB attributes, palettes; a line drawn as mode 3 ends, writes inside a line replayed at their place |
//! | [`apu`] | The four channels, the frame sequencer, the mixer; samples at 48 kHz |
//! | [`music`] | Notes read from the APU's register writes, for instruments to play the music again |
//! | [`timer`] | DIV and TIMA in closed form |
//! | [`color`] | RGB555 to the host's pixels |
//! | [`tiles`] | The tile layer: each pixel's tile, texel and colours, for drawing with textures |
//! | [`wide`] | A wider view around the picture: the background beyond the screen from a map the game provides |
//!
//! OAM DMA, HDMA, the joypad and the serial port live in the runtime's bus, which owns the memory
//! they touch.

pub mod apu;
pub mod color;
pub mod music;
pub mod objects;
pub mod ppu;
pub mod tiles;
pub mod timer;
pub mod wide;

/// The screen in pixels.
pub const SCREEN_W: usize = 160;
pub const SCREEN_H: usize = 144;

/// Dots (the PPU's clock, 4 194 304 Hz) per frame: 154 lines of 456 dots.
pub const DOTS_PER_LINE: u32 = 456;
pub const LINES_PER_FRAME: u32 = 154;
pub const DOTS_PER_FRAME: u32 = DOTS_PER_LINE * LINES_PER_FRAME;
pub const DOTS_PER_SECOND: u32 = 4_194_304;

/// Frames per second: about 59.7275.
pub fn frame_rate() -> f64 {
    f64::from(DOTS_PER_SECOND) / f64::from(DOTS_PER_FRAME)
}

#[cfg(test)]
mod tests {
    #[test]
    fn frame_rate() {
        assert_eq!(super::DOTS_PER_FRAME, 70224);
        assert!((super::frame_rate() - 59.7275).abs() < 1e-4);
    }
}
