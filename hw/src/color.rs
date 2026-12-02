// SPDX-License-Identifier: MIT
//! RGB555 (the Color Game Boy's palette entries) to the host's `0x00RRGGBB`.

/// How colours are shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Colors {
    /// Each 5-bit channel scaled to 8 bits: the colours as the game stores them.
    #[default]
    Raw,
    /// Closer to the Color Game Boy's LCD: the channels bleed into each other and the colours are
    /// less saturated (our own coefficients).
    Lcd,
}

impl Colors {
    pub fn rgb(self, c: u16) -> u32 {
        let r = u32::from(c & 0x1f);
        let g = u32::from((c >> 5) & 0x1f);
        let b = u32::from((c >> 10) & 0x1f);
        let (r, g, b) = match self {
            Colors::Raw => (
                (r << 3) | (r >> 2),
                (g << 3) | (g >> 2),
                (b << 3) | (b >> 2),
            ),
            Colors::Lcd => {
                let mix =
                    |x: u32, y: u32, z: u32| ((x * 26 + y * 4 + z * 2) * 255 / (32 * 31)).min(255);
                (
                    mix(r, g, b),
                    (g * 24 + b * 8) * 255 / (32 * 31),
                    mix(b, g, r).min(255),
                )
            }
        };
        (r << 16) | (g << 8) | b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_white_and_black() {
        assert_eq!(Colors::Raw.rgb(0x7fff), 0x00ff_ffff);
        assert_eq!(Colors::Raw.rgb(0), 0);
        assert_eq!(Colors::Raw.rgb(0x001f), 0x00ff_0000);
    }

    #[test]
    fn lcd_white_stays_white() {
        assert_eq!(Colors::Lcd.rgb(0x7fff), 0x00ff_ffff);
    }
}
