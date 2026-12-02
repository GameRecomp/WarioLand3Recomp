// SPDX-License-Identifier: MIT
//! Game Boy and Game Boy Color cartridge images.
//!
//! [`Header::parse`] reads the cartridge header at `0x0100..0x0150` (entry point, logo, title,
//! the CGB flag, the cartridge type, the ROM and RAM sizes and both checksums) and
//! [`Header::problems`] says what does not hold. [`Rom`] splits an image into its 16 KiB banks:
//! bank 0 is always at `0x0000..0x4000`, bank `n` at `0x4000..0x8000` once the MBC selects it.
//!
//! Nothing here reads files: callers hand in bytes, so the crate also runs in the browser.

use std::fmt;

/// Size of one ROM bank.
pub const ROM_BANK: usize = 0x4000;
/// Size of one cartridge RAM bank.
pub const RAM_BANK: usize = 0x2000;

/// The Nintendo logo every licensed cartridge carries at `0x0104` (the boot ROM checks it).
pub const LOGO: [u8; 48] = [
    0xce, 0xed, 0x66, 0x66, 0xcc, 0x0d, 0x00, 0x0b, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0c, 0x00, 0x0d,
    0x00, 0x08, 0x11, 0x1f, 0x88, 0x89, 0x00, 0x0e, 0xdc, 0xcc, 0x6e, 0xe6, 0xdd, 0xdd, 0xd9, 0x99,
    0xbb, 0xbb, 0x67, 0x63, 0x6e, 0x0e, 0xec, 0xcc, 0xdd, 0xdc, 0x99, 0x9f, 0xbb, 0xb9, 0x33, 0x3e,
];

/// What the cartridge asks of a Color Game Boy (`0x0143`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CgbMode {
    /// A Game Boy cartridge: a Color Game Boy runs it in compatibility mode.
    Dmg,
    /// Runs on both, with colours on the Color Game Boy (`0x80`).
    Enhanced,
    /// Runs only on the Color Game Boy (`0xC0`).
    Only,
}

/// The memory bank controller and what the cartridge has besides ROM (`0x0147`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartType {
    pub code: u8,
    pub mbc: Mbc,
    pub ram: bool,
    pub battery: bool,
    pub timer: bool,
    pub rumble: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mbc {
    None,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
    /// A controller this project does not run (MMM01, MBC6, MBC7, HuC1, HuC3, the camera...).
    Other,
}

impl CartType {
    pub fn from_code(code: u8) -> CartType {
        let t = |mbc, ram, battery, timer, rumble| CartType {
            code,
            mbc,
            ram,
            battery,
            timer,
            rumble,
        };
        match code {
            0x00 => t(Mbc::None, false, false, false, false),
            0x01 => t(Mbc::Mbc1, false, false, false, false),
            0x02 => t(Mbc::Mbc1, true, false, false, false),
            0x03 => t(Mbc::Mbc1, true, true, false, false),
            0x05 => t(Mbc::Mbc2, true, false, false, false),
            0x06 => t(Mbc::Mbc2, true, true, false, false),
            0x08 => t(Mbc::None, true, false, false, false),
            0x09 => t(Mbc::None, true, true, false, false),
            0x0f => t(Mbc::Mbc3, false, true, true, false),
            0x10 => t(Mbc::Mbc3, true, true, true, false),
            0x11 => t(Mbc::Mbc3, false, false, false, false),
            0x12 => t(Mbc::Mbc3, true, false, false, false),
            0x13 => t(Mbc::Mbc3, true, true, false, false),
            0x19 => t(Mbc::Mbc5, false, false, false, false),
            0x1a => t(Mbc::Mbc5, true, false, false, false),
            0x1b => t(Mbc::Mbc5, true, true, false, false),
            0x1c => t(Mbc::Mbc5, false, false, false, true),
            0x1d => t(Mbc::Mbc5, true, false, false, true),
            0x1e => t(Mbc::Mbc5, true, true, false, true),
            _ => t(Mbc::Other, false, false, false, false),
        }
    }
}

impl fmt::Display for CartType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.mbc)?;
        for (on, name) in [
            (self.ram, "RAM"),
            (self.battery, "BATTERY"),
            (self.timer, "TIMER"),
            (self.rumble, "RUMBLE"),
        ] {
            if on {
                write!(f, "+{name}")?;
            }
        }
        write!(f, " (0x{:02x})", self.code)
    }
}

/// The cartridge header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// The four bytes at `0x0100` (usually `nop; jp nnnn`).
    pub entry: [u8; 4],
    pub logo_ok: bool,
    /// Up to 11 characters on Color Game Boy cartridges (15 on older ones).
    pub title: String,
    /// The four-character code at `0x013F` (Color Game Boy cartridges).
    pub manufacturer: String,
    pub cgb: CgbMode,
    /// `0x0144..0x0146` when `old_licensee` is `0x33`, else the old code in hex.
    pub licensee: String,
    pub old_licensee: u8,
    pub sgb: bool,
    pub cart: CartType,
    /// ROM size in bytes, from `0x0148`.
    pub rom_size: usize,
    /// Cartridge RAM size in bytes, from `0x0149` (MBC2's built-in 512 half-bytes count as 512).
    pub ram_size: usize,
    /// `0x014A`: false for Japan, true elsewhere.
    pub overseas: bool,
    pub version: u8,
    pub header_checksum: u8,
    pub header_checksum_computed: u8,
    pub global_checksum: u16,
}

/// Why bytes are not a cartridge image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooShort(usize),
    RomSizeCode(u8),
    RamSizeCode(u8),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooShort(n) => write!(f, "{n} bytes: too short for a cartridge header"),
            Error::RomSizeCode(c) => write!(f, "unknown ROM size code 0x{c:02x}"),
            Error::RamSizeCode(c) => write!(f, "unknown RAM size code 0x{c:02x}"),
        }
    }
}

impl std::error::Error for Error {}

/// The header checksum over `0x0134..0x014D`, as the boot ROM computes it.
pub fn header_checksum(rom: &[u8]) -> u8 {
    rom[0x134..0x14d]
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1))
}

/// The sum of every byte but the two of the global checksum itself (nothing checks it).
pub fn global_checksum(rom: &[u8]) -> u16 {
    let sum = rom.iter().fold(0u16, |s, &b| s.wrapping_add(u16::from(b)));
    sum.wrapping_sub(u16::from(rom[0x14e]))
        .wrapping_sub(u16::from(rom[0x14f]))
}

fn text(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                b as char
            } else {
                '?'
            }
        })
        .collect()
}

impl Header {
    pub fn parse(rom: &[u8]) -> Result<Header, Error> {
        if rom.len() < 0x150 {
            return Err(Error::TooShort(rom.len()));
        }
        let cgb = match rom[0x143] {
            0xc0 => CgbMode::Only,
            0x80 => CgbMode::Enhanced,
            _ => CgbMode::Dmg,
        };
        // Colour cartridges end the title at 0x13E; the manufacturer code follows.
        let (title, manufacturer) = if cgb == CgbMode::Dmg {
            (text(&rom[0x134..0x144]), String::new())
        } else {
            (text(&rom[0x134..0x13f]), text(&rom[0x13f..0x143]))
        };
        let rom_size = match rom[0x148] {
            c @ 0x00..=0x08 => 0x8000usize << c,
            c => return Err(Error::RomSizeCode(c)),
        };
        let cart = CartType::from_code(rom[0x147]);
        let ram_size = match rom[0x149] {
            0x00 if cart.mbc == Mbc::Mbc2 => 512,
            0x00 => 0,
            0x01 => 0x800,
            0x02 => 0x2000,
            0x03 => 0x8000,
            0x04 => 0x20000,
            0x05 => 0x10000,
            c => return Err(Error::RamSizeCode(c)),
        };
        let old_licensee = rom[0x14b];
        let licensee = if old_licensee == 0x33 {
            text(&rom[0x144..0x146])
        } else {
            format!("{old_licensee:02x}")
        };
        Ok(Header {
            entry: [rom[0x100], rom[0x101], rom[0x102], rom[0x103]],
            logo_ok: rom[0x104..0x134] == LOGO,
            title,
            manufacturer,
            cgb,
            licensee,
            old_licensee,
            sgb: rom[0x146] == 0x03,
            cart,
            rom_size,
            ram_size,
            overseas: rom[0x14a] != 0,
            version: rom[0x14c],
            header_checksum: rom[0x14d],
            header_checksum_computed: header_checksum(rom),
            global_checksum: u16::from_be_bytes([rom[0x14e], rom[0x14f]]),
        })
    }

    pub fn rom_banks(&self) -> usize {
        self.rom_size / ROM_BANK
    }

    pub fn ram_banks(&self) -> usize {
        self.ram_size.div_ceil(RAM_BANK)
    }

    /// What does not hold for `rom` under this header; empty for a good dump.
    pub fn problems(&self, rom: &[u8]) -> Vec<String> {
        let mut p = Vec::new();
        if !self.logo_ok {
            p.push("the logo at 0x0104 is not Nintendo's".to_string());
        }
        if self.header_checksum != self.header_checksum_computed {
            p.push(format!(
                "header checksum 0x{:02x}, computed 0x{:02x}",
                self.header_checksum, self.header_checksum_computed
            ));
        }
        if rom.len() != self.rom_size {
            p.push(format!(
                "{} bytes, the header says {}",
                rom.len(),
                self.rom_size
            ));
        } else if global_checksum(rom) != self.global_checksum {
            p.push(format!(
                "global checksum 0x{:04x}, computed 0x{:04x}",
                self.global_checksum,
                global_checksum(rom)
            ));
        }
        if self.cart.mbc == Mbc::Other {
            p.push(format!("cartridge type {} is not supported", self.cart));
        }
        p
    }
}

/// A cartridge image split into banks.
pub struct Rom<'a> {
    pub bytes: &'a [u8],
    pub header: Header,
}

impl<'a> Rom<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Rom<'a>, Error> {
        Ok(Rom {
            header: Header::parse(bytes)?,
            bytes,
        })
    }

    pub fn banks(&self) -> usize {
        self.bytes.len() / ROM_BANK
    }

    /// The 16 KiB of bank `n` (bank numbers wrap at the image's size, as on the cartridge).
    pub fn bank(&self, n: usize) -> &'a [u8] {
        let n = n % self.banks().max(1);
        &self.bytes[n * ROM_BANK..(n + 1) * ROM_BANK]
    }

    /// The byte the CPU sees at `addr` (below `0x8000`) with bank `bank` mapped at `0x4000`.
    pub fn byte(&self, bank: usize, addr: u16) -> u8 {
        let a = usize::from(addr);
        if a < ROM_BANK {
            self.bytes[a]
        } else {
            self.bank(bank)[a - ROM_BANK]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64 KiB image with a correct header, made here (no game data in the repository).
    fn image() -> Vec<u8> {
        let mut rom = vec![0u8; 0x10000];
        rom[0x100..0x104].copy_from_slice(&[0x00, 0xc3, 0x50, 0x01]);
        rom[0x104..0x134].copy_from_slice(&LOGO);
        rom[0x134..0x13a].copy_from_slice(b"RCTEST");
        rom[0x13f..0x143].copy_from_slice(b"ABCD");
        rom[0x143] = 0xc0;
        rom[0x144..0x146].copy_from_slice(b"00");
        rom[0x147] = 0x1b;
        rom[0x148] = 0x01;
        rom[0x149] = 0x03;
        rom[0x14a] = 0x01;
        rom[0x14b] = 0x33;
        rom[0x14d] = header_checksum(&rom);
        let g = global_checksum(&rom).to_be_bytes();
        rom[0x14e..0x150].copy_from_slice(&g);
        rom
    }

    #[test]
    fn parses_a_colour_mbc5_header() {
        let rom = image();
        let h = Header::parse(&rom).unwrap();
        assert_eq!(h.title, "RCTEST");
        assert_eq!(h.manufacturer, "ABCD");
        assert_eq!(h.cgb, CgbMode::Only);
        assert_eq!(h.cart.mbc, Mbc::Mbc5);
        assert!(h.cart.ram && h.cart.battery && !h.cart.rumble);
        assert_eq!(h.rom_banks(), 4);
        assert_eq!(h.ram_banks(), 4);
        assert!(h.problems(&rom).is_empty(), "{:?}", h.problems(&rom));
    }

    #[test]
    fn reports_a_bad_checksum_and_size() {
        let mut rom = image();
        rom[0x134] ^= 1;
        rom.truncate(0x8000);
        let p = Header::parse(&rom).unwrap().problems(&rom);
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn banks_wrap() {
        let mut bytes = image();
        bytes[3 * ROM_BANK + 5] = 0x77;
        let rom = Rom::new(&bytes).unwrap();
        assert_eq!(rom.byte(3, 0x4005), 0x77);
        assert_eq!(rom.byte(7, 0x4005), 0x77);
        assert_eq!(rom.byte(3, 0x0100), 0x00);
    }
}
