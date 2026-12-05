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
use wl3save::json;

/// Set when the machine saves (by the same rules as natively: the game closes cartridge RAM
/// after writing it, or a second passed since the last write); the page asks with
/// [`wl3_sram_dirty`] and keeps [`wl3_save_json`] in its storage (`WarioLand3.json`, as the
/// window's; docs/SAVES.md).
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

/// The levels' names from the cartridge, the window's own (games/warioland3).
#[path = "../../warioland3/src/names.rs"]
mod names;
/// The developer menu's changes to the progress, the window's own (games/warioland3).
#[path = "../../warioland3/src/progress.rs"]
mod progress;
/// What rumbles, the window's own (games/warioland3).
#[path = "../../warioland3/src/rumble.rs"]
mod rumble;
mod shell;
/// The developer menu's way into a level, the window's own (games/warioland3).
#[path = "../../warioland3/src/teleport.rs"]
mod teleport;
/// Wario Land 3's surroundings for the wider view, the window's own (games/warioland3).
#[allow(dead_code)]
#[path = "../../warioland3/src/wide.rs"]
mod wide;

thread_local! {
    static MACHINE: RefCell<Option<Machine>> = const { RefCell::new(None) };
    /// The save's `extra` (kept as found, with when, how often and how long) and the JSON last
    /// made for the page, and the time played before this page.
    static EXTRA: RefCell<(json::Extra, Vec<u8>, u64)> = RefCell::new(Default::default());
    static IO: RefCell<Io> = RefCell::new(Io::default());
    /// On the way into a level (the developer menu): frames since starting again, and the
    /// surroundings that tell when the level shows.
    /// On the way into a level: frames so far, the level's place, the target, frames in the
    /// level so far.
    static ARRIVING: RefCell<Option<(u64, wide::Levels, rc_platform::Teleport, u64)>> =
        const { RefCell::new(None) };
}

/// What the page and the machine exchange.
#[derive(Default)]
struct Io {
    buttons: u8,
    fast_forward: bool,
    rewind: bool,
    audio: Vec<i16>,
}

struct WebHost;

impl Host for WebHost {
    fn frame(
        &mut self,
        p: &Picture,
        t: Option<&rc_runtime::hw::tiles::TileFrame>,
        w: Option<&rc_runtime::hw::wide::Wide>,
    ) -> Input {
        shell::frame(p, t, w);
        let (buttons, fast_forward, rewind) = IO.with(|io| {
            let io = io.borrow();
            (io.buttons, io.fast_forward, io.rewind)
        });
        Input {
            buttons,
            fast_forward,
            rewind,
            teleport: shell::take_teleport(),
            edit: shell::take_edit(),
            ..Input::default()
        }
    }

    fn view(&self) -> Option<(usize, usize)> {
        shell::view()
    }

    fn wants_objects(&self) -> bool {
        shell::wants_objects()
    }

    fn sprite_limit(&self) -> bool {
        shell::sprite_limit()
    }

    fn english(&self) -> Option<bool> {
        shell::english()
    }

    fn view_margin(&self) -> usize {
        shell::view_margin()
    }

    fn audio(&mut self, samples: &[i16]) {
        let mut samples = samples.to_vec();
        shell::mix_music(&mut samples);
        IO.with(|io| io.borrow_mut().audio.extend_from_slice(&samples));
    }

    fn rumble(&mut self, r: rc_platform::Rumble) {
        shell::rumble(r);
    }

    fn rewind(&self) -> bool {
        shell::rewind()
    }

    fn music_channels(&self) -> u8 {
        shell::music_channels()
    }

    fn music_chords(&self) -> bool {
        shell::music_chords()
    }

    fn music(&mut self, events: &[(usize, rc_runtime::hw::music::Event)]) {
        shell::music(events);
    }
}

/// The game's instrument map for `music = instruments` (the window's).
const MUSIC_MAP: &str = include_str!("../../../assets/music/warioland3.toml");
/// The built-in SoundFont (the window's): the instruments when the page keeps none.
const SOUNDFONT: &[u8] = include_bytes!("../../../assets/music/GeneralUser-GS-subset.sf2");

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

/// The machine with the dump inserted and the save (the JSON save, or the raw cartridge RAM of
/// an older one; none: empty); 0 on success, 1 for a dump that is none, 2 for a JSON save that
/// cannot be read (the page then stops rather than save over it).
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
    shell::set_level_names(names::level_names(rom));
    let mut m = Machine::new(
        rom,
        header.ram_size,
        Box::new(WebHost),
        Box::new(PageBattery),
    );
    let sram = bytes(sram, sram_len);
    if json::is_json(sram) {
        let Some((save, extra)) = std::str::from_utf8(sram)
            .ok()
            .and_then(|t| json::from_json(t).ok())
        else {
            return 2;
        };
        m.bus.load_sram(&save.bytes);
        EXTRA.with(|e| {
            let mut e = e.borrow_mut();
            e.2 = extra.play_seconds;
            e.0 = extra;
        });
    } else if !sram.is_empty() {
        m.bus.load_sram(sram);
    }
    m.surroundings = Some(Box::new(wide::Levels::default()));
    MACHINE.with(|cell| *cell.borrow_mut() = Some(m));
    shell::machine_changed();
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

/// Runs one frame with `buttons` held (`flags`: bit 0 fast forward, no smoothing between frames;
/// bit 1 rewind held); the frames so far.
#[no_mangle]
pub extern "C" fn wl3_frame(buttons: u32, flags: u32) -> u32 {
    IO.with(|io| {
        let mut io = io.borrow_mut();
        io.buttons = buttons as u8;
        io.fast_forward = flags & 1 != 0;
        io.rewind = flags & 2 != 0;
    });
    let (frames, started_again) = MACHINE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let Some(m) = cell.as_mut() else {
            return (0, false);
        };
        let mut started_again = false;
        let run = |m: &mut Machine| {
            if rc_runtime::lifted::available() {
                m.run_lifted_for(1);
            } else {
                m.run_interpreted_for(1);
            }
        };
        if ARRIVING.with(|a| a.borrow().is_some()) {
            arrive(m, &run);
        } else {
            run(m);
        }
        // A save the game cannot read (no game played yet): nothing happens.
        if let Some((t, Ok(sram))) = m
            .teleport
            .take()
            .map(|t| (t, teleport::save_for(m.bus.sram(), t)))
        {
            m.reset(&sram);
            m.surroundings = Some(Box::new(wide::Levels::default()));
            ARRIVING.with(|a| *a.borrow_mut() = Some((0, wide::Levels::default(), t, 0)));
            started_again = true;
        }
        (m.frames as u32, started_again)
    });
    if started_again {
        // The new machine's colours and tile layer, as the settings ask.
        shell::machine_changed();
    }
    frames
}

/// On the way into a level: a page frame runs up to a second of the game's, A pressed on the
/// title and the map, without sound, until the level shows.
fn arrive(m: &mut Machine, run: &dyn Fn(&mut Machine)) {
    let fast_before = IO.with(|io| std::mem::replace(&mut io.borrow_mut().fast_forward, true));
    for _ in 0..60 {
        let Some((k, t, in_level_for)) =
            ARRIVING.with(|a| a.borrow().as_ref().map(|a| (a.0, a.2, a.3)))
        else {
            break;
        };
        m.buttons_override = Some(teleport::buttons_for(k, &m.bus, t));
        teleport::steer(&mut m.bus, t, in_level_for);
        run(m);
        let in_level = ARRIVING.with(|a| {
            let mut a = a.borrow_mut();
            let (n, levels, _, in_level_for) = a.as_mut().unwrap();
            *n += 1;
            let in_level = rc_runtime::Surroundings::origin(levels, &m.bus).is_some();
            *in_level_for = if in_level { *in_level_for + 1 } else { 0 };
            in_level
        });
        let there = teleport::there(&m.bus, t, in_level);
        if teleport::arrived(k, there) || m.teleport.is_some() {
            if there {
                teleport::settle(&mut m.bus, t);
            }
            ARRIVING.with(|a| *a.borrow_mut() = None);
            m.buttons_override = None;
            break;
        }
    }
    IO.with(|io| io.borrow_mut().fast_forward = fast_before);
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

/// The cartridge RAM as the JSON save, written at `now` (seconds since 1970); its length is
/// [`wl3_save_json_len`]. The time played counts the frames run (59.73 a second).
#[no_mangle]
pub extern "C" fn wl3_save_json(now: f64) -> *const u8 {
    MACHINE.with(|cell| {
        let cell = cell.borrow();
        let Some(m) = cell.as_ref() else {
            return std::ptr::null();
        };
        let Ok(save) = wl3save::Save::new(m.bus.sram().to_vec()) else {
            return std::ptr::null();
        };
        EXTRA.with(|e| {
            let (extra, out, before) = &mut *e.borrow_mut();
            extra.play_seconds = *before + (m.frames as f64 * 70224.0 / 4_194_304.0) as u64;
            extra.writes += 1;
            extra.written = Some(json::utc(now as u64));
            extra.program = Some(concat!("warioland3-web ", env!("CARGO_PKG_VERSION")).into());
            *out = json::to_json(&save, extra).into_bytes();
            out.as_ptr()
        })
    })
}

/// A save the player brings (the JSON save, or a cartridge's raw `.sav`) as the JSON save the
/// page keeps, written at `now`; its length is [`wl3_save_json_len`]. Null for one that is
/// neither (the page keeps its own then).
#[no_mangle]
pub extern "C" fn wl3_import_save(p: *const u8, len: usize, now: f64) -> *const u8 {
    let given = bytes(p, len);
    let found = if json::is_json(given) {
        std::str::from_utf8(given)
            .ok()
            .and_then(|t| json::from_json(t).ok())
    } else {
        wl3save::Save::new(given.to_vec())
            .ok()
            .map(|s| (s, json::Extra::default()))
    };
    let Some((save, mut extra)) = found else {
        return std::ptr::null();
    };
    if extra.written.is_none() {
        extra.written = Some(json::utc(now as u64));
    }
    EXTRA.with(|e| {
        let out = &mut e.borrow_mut().1;
        *out = json::to_json(&save, &extra).into_bytes();
        out.as_ptr()
    })
}

#[no_mangle]
pub extern "C" fn wl3_save_json_len() -> usize {
    EXTRA.with(|e| e.borrow().1.len())
}

/// Whether the machine saved since the last call: then the page keeps [`wl3_save_json`].
#[no_mangle]
pub extern "C" fn wl3_sram_dirty() -> u32 {
    u32::from(SAVED.swap(false, Ordering::Relaxed))
}
