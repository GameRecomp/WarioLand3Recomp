// SPDX-License-Identifier: MIT
//! The browser player's runtime module: the runtime and the hardware built for
//! `wasm32-unknown-unknown`, driven by `web/player.js` through plain exports (no wasm-bindgen).
//!
//! The page runs one frame at a time ([`wl3_frame`], once per animation frame). The machine stops
//! at the frame's end, and lifted code unwinds to the dispatcher as it does whenever it stops; the
//! next call carries on at `pc`. So nothing needs to suspend a WebAssembly stack (no JSPI), and the
//! guest runs on the page's thread with nothing to share.
//!
//! The game's code is a second module (`rc-emit-wasm`, made by the converter page) that imports
//! this one's memory, function table and helpers (`rc_h_*`, in `rc_runtime::native::wasm`); the
//! page puts its functions into the table and passes their entries to [`wl3_register`].
#![cfg(target_family = "wasm")]

use rc_platform::{Host, Input, Picture};
use rc_runtime::{Battery, Machine};
use std::sync::atomic::{AtomicBool, Ordering};

/// Set when the machine saves (by the same rules as natively: the game closes cartridge RAM
/// after writing it, or a second passed since the last write); the page asks with
/// [`wl3_sram_dirty`] and keeps [`wl3_sram`] in its storage.
static SAVED: AtomicBool = AtomicBool::new(false);

/// The page's battery: the cartridge RAM stays in the machine, saving only tells the page.
struct PageBattery;

impl Battery for PageBattery {
    fn load(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn save(&mut self, _data: &[u8]) {
        SAVED.store(true, Ordering::Relaxed);
    }
}
use std::cell::RefCell;

thread_local! {
    static MACHINE: RefCell<Option<Machine>> = const { RefCell::new(None) };
    static IO: RefCell<Io> = RefCell::new(Io::default());
}

/// What the page and the machine exchange.
#[derive(Default)]
struct Io {
    buttons: u8,
    audio: Vec<i16>,
    rgba: Vec<u8>,
}

struct WebHost;

impl Host for WebHost {
    fn frame(
        &mut self,
        _p: &Picture,
        _t: Option<&rc_runtime::hw::tiles::TileFrame>,
        _w: Option<&rc_runtime::hw::wide::Wide>,
    ) -> Input {
        let buttons = IO.with(|io| io.borrow().buttons);
        Input {
            buttons,
            ..Input::default()
        }
    }

    fn audio(&mut self, samples: &[i16]) {
        IO.with(|io| io.borrow_mut().audio.extend_from_slice(samples));
    }
}

/// `len` bytes for the page to fill (never freed: the page asks a few times).
#[no_mangle]
pub extern "C" fn wl3_alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len];
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

fn bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    // SAFETY: the page passes memory it got from `wl3_alloc` and filled, `len` bytes of it.
    unsafe { std::slice::from_raw_parts(p, len) }
}

/// The machine with the dump inserted and the saved cartridge RAM (or none); 0 on success.
#[no_mangle]
pub extern "C" fn wl3_init(
    rom: *const u8,
    rom_len: usize,
    sram: *const u8,
    sram_len: usize,
) -> i32 {
    let rom = bytes(rom, rom_len);
    let Ok(header) = rc_gb::Header::parse(rom) else {
        return 1;
    };
    let mut m = Machine::new(
        rom,
        header.ram_size,
        Box::new(WebHost),
        Box::new(PageBattery),
    );
    if sram_len > 0 {
        m.bus.load_sram(bytes(sram, sram_len));
    }
    MACHINE.with(|cell| *cell.borrow_mut() = Some(m));
    0
}

/// The code module's entries ((bank << 16 | address, function index) pairs, `count` of them);
/// its functions are in the table from `table_base` on.
#[no_mangle]
pub extern "C" fn wl3_register(entries: *const u8, count: usize, table_base: u32) {
    let b = bytes(entries, count * 8);
    let list: Vec<(u32, u32)> = b
        .chunks(8)
        .map(|c| {
            (
                u32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                u32::from_le_bytes([c[4], c[5], c[6], c[7]]),
            )
        })
        .collect();
    rc_runtime::lifted::register_wasm(&list, table_base);
}

/// Runs one frame with `buttons` held; the frames so far.
#[no_mangle]
pub extern "C" fn wl3_frame(buttons: u32) -> u32 {
    IO.with(|io| io.borrow_mut().buttons = buttons as u8);
    MACHINE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(m) = cell.as_mut() else { return 0 };
        if rc_runtime::lifted::available() {
            m.run_lifted_for(1);
        } else {
            m.run_interpreted_for(1);
        }
        m.frames as u32
    })
}

/// The picture as RGBA, 160 × 144 × 4 bytes.
#[no_mangle]
pub extern "C" fn wl3_picture() -> *const u8 {
    MACHINE.with(|cell| {
        let cell = cell.borrow();
        let Some(m) = cell.as_ref() else {
            return std::ptr::null();
        };
        IO.with(|io| {
            let mut io = io.borrow_mut();
            io.rgba.clear();
            for &p in m.bus.ppu.picture.iter() {
                io.rgba
                    .extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
            }
            io.rgba.as_ptr()
        })
    })
}

/// The samples made since the last call (interleaved stereo i16 at 48 kHz): where and how many.
#[no_mangle]
pub extern "C" fn wl3_audio() -> *const i16 {
    IO.with(|io| io.borrow().audio.as_ptr())
}

#[no_mangle]
pub extern "C" fn wl3_audio_len() -> usize {
    IO.with(|io| io.borrow().audio.len())
}

#[no_mangle]
pub extern "C" fn wl3_audio_clear() {
    IO.with(|io| io.borrow_mut().audio.clear());
}

/// The cartridge RAM, for the page to keep when [`wl3_sram_dirty`] says it changed.
#[no_mangle]
pub extern "C" fn wl3_sram() -> *const u8 {
    MACHINE.with(|cell| {
        cell.borrow()
            .as_ref()
            .map_or(std::ptr::null(), |m| m.bus.sram().as_ptr())
    })
}

#[no_mangle]
pub extern "C" fn wl3_sram_len() -> usize {
    MACHINE.with(|cell| cell.borrow().as_ref().map_or(0, |m| m.bus.sram().len()))
}

/// Whether the machine saved since the last call: then the page keeps [`wl3_sram`].
#[no_mangle]
pub extern "C" fn wl3_sram_dirty() -> u32 {
    u32::from(SAVED.swap(false, Ordering::Relaxed))
}

/// The colours: 0 as the game stores them, 1 closer to the Color Game Boy's screen (the
/// settings' `colors = raw | lcd`).
#[no_mangle]
pub extern "C" fn wl3_set_colors(lcd: u32) {
    MACHINE.with(|cell| {
        if let Some(m) = cell.borrow_mut().as_mut() {
            m.bus.ppu.set_colors(if lcd != 0 {
                rc_runtime::hw::color::Colors::Lcd
            } else {
                rc_runtime::hw::color::Colors::Raw
            });
        }
    });
}
