// SPDX-License-Identifier: MIT
//! The Game Boy Color's hardware besides the CPU, driven by the runtime's cycle counter
//! (docs/ARCHITECTURE.md, "Hardware").
//!
//! Planned modules (docs/PLAN.md, M1):
//!
//! | Module | Job |
//! |--------|-----|
//! | `ppu` | LCDC, STAT, LY/LYC, scrolling, the window; BG, window and objects with CGB attributes and priorities; two VRAM banks; eight BG and eight object palettes (RGB555); rendered a line at a time when the runtime catches up, mid-line writes replayed at their dot |
//! | `dma` | OAM DMA, CGB general and HBlank HDMA (which stalls the CPU) |
//! | `apu` | The four channels, the frame sequencer, wave RAM, PCM12/PCM34; samples at the host's rate, generated when the runtime catches up |
//! | `timer` | DIV and TIMA from one internal counter, with the falling-edge rules |
//! | `joypad` | P1 from the host's buttons, the joypad interrupt |
//! | `serial` | No link partner: transfers with the internal clock complete with `0xFF` |
//! | `color` | RGB555 to the host's pixels: raw, or corrected as on the Color Game Boy's LCD (a 32768-entry table) |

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
