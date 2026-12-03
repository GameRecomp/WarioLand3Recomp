// SPDX-License-Identifier: MIT
//! What the window does around the game, for the page: the settings (the window's
//! `WarioLand3Recomp.cfg`, kept by the page), the settings menu, the wider view, the smoothing
//! between frames on fast displays, and the tiles as textures from the shared atlas. The page
//! only draws what [`wl3_present`] lays out (WebGL: a picture, the atlas's quads, the menu).

use crate::MACHINE;
use rc_platform::atlas::Atlas;
use rc_platform::menu::{Item, Menu, Outcome, Press};
use rc_platform::settings::{PadLayout, Settings, Touch};
use rc_platform::tiles::{Mode, Pack, Textures};
use rc_platform::Picture;
use rc_runtime::hw::objects::{object_steps, Objects};
use rc_runtime::hw::tiles::TileFrame;
use rc_runtime::hw::wide::{camera_step, step_offset, Wide};
use rc_runtime::hw::{SCREEN_H, SCREEN_W};
use std::cell::RefCell;
use std::collections::HashMap;

/// The menu's lines in the browser: the window's but its size and vsync (the page's own).
const ITEMS: [Item; 17] = [
    Item::Fullscreen,
    Item::IntegerScale,
    Item::Colors,
    Item::FrameBlend,
    Item::Volume,
    Item::Gamepad,
    Item::Touch,
    Item::Tiles,
    Item::Font,
    Item::Pack,
    Item::View,
    Item::Zoom,
    Item::Interpolate,
    Item::FastForward,
    Item::ShowFps,
    Item::Save,
    Item::Close,
];

/// The largest factor tiles are smoothed at in the browser.
const BROWSER_FACTOR: usize = 8;

/// The view's margin when smoothing between frames (as the window's).
const MARGIN: usize = 8;

#[derive(Default)]
struct Shell {
    settings: Settings,
    menu: Option<Menu>,
    /// The packs in the page's storage, and the chosen one's files.
    packs: Vec<String>,
    pack_files: HashMap<String, Vec<u8>>,
    /// The page's shape (width / height) and its display's refresh rate.
    aspect: f32,
    refresh: f32,
    /// The last frame: its picture (blended when asked), its tile layer, the wider view.
    picture: Vec<u32>,
    previous: Vec<u32>,
    tiles: Option<TileFrame>,
    wide: Option<Wide>,
    fast: bool,
    /// Smoothing: the camera's and each object's step from the frame before.
    last_origin: Option<(i32, i32)>,
    step: Option<(i32, i32)>,
    last_oam: Option<[u8; 160]>,
    obj_steps: Option<[(i32, i32); 40]>,
    textures: Option<Textures>,
    atlas: Atlas,
    out: Out,
}

/// What [`wl3_present`] lays out for the page.
#[derive(Default)]
struct Out {
    scene: Vec<f32>,
    base: Vec<u8>,
    uploads: Vec<u8>,
    corners: Vec<f32>,
    menu: Vec<u8>,
    text: Vec<u8>,
}

thread_local! {
    static SHELL: RefCell<Shell> = RefCell::new(Shell {
        aspect: SCREEN_W as f32 / SCREEN_H as f32,
        refresh: 60.0,
        picture: vec![0; SCREEN_W * SCREEN_H],
        previous: vec![0; SCREEN_W * SCREEN_H],
        ..Shell::default()
    });
}

impl Shell {
    fn margin(&self) -> usize {
        if self.settings.interpolate {
            MARGIN
        } else {
            0
        }
    }

    /// Pictures between frames: asked for, and a display faster than the game.
    fn interpolating(&self) -> bool {
        self.settings.interpolate && self.refresh >= 70.0
    }

    /// The textures as the settings ask (none without tiles), the atlas forgotten.
    fn remake_textures(&mut self) {
        let mode = self.settings.tile_mode();
        let font = self.settings.font;
        self.atlas.clear();
        self.textures = (mode != Mode::Off).then(|| {
            let pack = (!self.settings.pack.is_empty() && !self.pack_files.is_empty())
                .then(|| Pack::Files(self.pack_files.clone()));
            let mut t = Textures::with_pack(mode, pack, None);
            if font {
                t.use_outline_font();
            }
            t
        });
    }
}

/// The settings into the machine: the colours and whether the PPU records the tile layer.
fn apply_to_machine() {
    let (lcd, tiles) = SHELL.with(|s| {
        let s = s.borrow();
        (
            s.settings.colors == "lcd",
            s.settings.tile_mode() != Mode::Off,
        )
    });
    MACHINE.with(|cell| {
        if let Some(m) = cell.borrow_mut().as_mut() {
            m.bus.ppu.set_colors(if lcd {
                rc_runtime::hw::color::Colors::Lcd
            } else {
                rc_runtime::hw::color::Colors::Raw
            });
            if m.bus.ppu.tiles.is_some() != tiles {
                m.bus.ppu.set_tile_layer(tiles);
            }
        }
    });
}

pub fn machine_changed() {
    apply_to_machine();
}

/// A finished frame, from the host.
pub fn frame(p: &Picture, t: Option<&TileFrame>, w: Option<&Wide>) {
    let fast = crate::IO.with(|io| io.borrow().fast_forward);
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        s.fast = fast;
        if s.settings.frame_blend {
            for ((o, &a), b) in s
                .picture
                .iter_mut()
                .zip(p.iter())
                .zip(s.previous.iter_mut())
            {
                *o = ((a & 0x00fe_fefe) >> 1) + ((*b & 0x00fe_fefe) >> 1);
                *b = a;
            }
        } else {
            s.picture.copy_from_slice(&p[..]);
            s.previous.copy_from_slice(&p[..]);
        }
        s.tiles = t.filter(|t| t.valid).cloned();
        let smooth = s.interpolating() && !fast;
        let origin = w.and_then(|w| w.origin);
        s.step = if smooth {
            camera_step(s.last_origin, origin, s.margin() as i32)
        } else {
            None
        };
        s.last_origin = origin;
        let objects = w.and_then(|w| w.objects.as_ref());
        s.obj_steps = match (smooth, objects, &s.last_oam) {
            (true, Some(o), Some(last)) => Some(object_steps(last, &o.oam, s.margin() as i32)),
            _ => None,
        };
        s.last_oam = objects.filter(|_| smooth).map(|o| o.oam);
        match (&mut s.wide, w) {
            (Some(mine), Some(w)) if (mine.width, mine.height) == (w.width, w.height) => {
                mine.clone_from(w)
            }
            (slot, w) => *slot = w.cloned(),
        }
    });
}

/// The view the page shows, when larger than the picture (as the window's).
pub fn view() -> Option<(usize, usize)> {
    SHELL.with(|s| {
        let s = s.borrow();
        let set = &s.settings;
        let original = set.view == "original" && set.zoom == 100;
        if original && !set.interpolate {
            return None;
        }
        let (vw, vh) = set.view_size(s.aspect);
        let m = 2 * s.margin();
        Some((vw + m, vh + m))
    })
}

pub fn wants_objects() -> bool {
    SHELL.with(|s| {
        let s = s.borrow();
        s.interpolating() && s.settings.tiles == "off" && !s.settings.frame_blend
    })
}

fn text_of(p: *const u8, len: usize) -> String {
    String::from_utf8_lossy(crate::bytes(p, len)).into_owned()
}

/// The settings file's text, as the page keeps it (unknown lines are dropped).
#[no_mangle]
pub extern "C" fn wl3_settings_load(p: *const u8, len: usize) {
    let (settings, _) = Settings::parse(&text_of(p, len));
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        s.settings = settings;
        s.remake_textures();
    });
    apply_to_machine();
}

/// The settings as the file's text, for the page to keep: where it is ([`wl3_out_len`]).
#[no_mangle]
pub extern "C" fn wl3_settings_text() -> *const u8 {
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        s.out.text = s.settings.to_text().into_bytes();
        s.out.text.as_ptr()
    })
}

/// The chosen pack's name (empty: none): where it is ([`wl3_out_len`]).
#[no_mangle]
pub extern "C" fn wl3_pack_name() -> *const u8 {
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        s.out.text = s.settings.pack.clone().into_bytes();
        s.out.text.as_ptr()
    })
}

/// The length of the text [`wl3_settings_text`] or [`wl3_pack_name`] made last.
#[no_mangle]
pub extern "C" fn wl3_out_len() -> usize {
    SHELL.with(|s| s.borrow().out.text.len())
}

/// The packs in the page's storage, a name a line.
#[no_mangle]
pub extern "C" fn wl3_packs(p: *const u8, len: usize) {
    let names: Vec<String> = text_of(p, len)
        .lines()
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();
    SHELL.with(|s| s.borrow_mut().packs = names);
}

/// A file of the chosen pack (`<shape>.png`, `font.ttf`, `glyphs.txt`); [`wl3_pack_done`] after
/// the last. `clear`: the first of a new pack.
#[no_mangle]
pub extern "C" fn wl3_pack_file(
    clear: u32,
    name: *const u8,
    name_len: usize,
    data: *const u8,
    data_len: usize,
) {
    let name = text_of(name, name_len);
    let data = crate::bytes(data, data_len).to_vec();
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        if clear != 0 {
            s.pack_files.clear();
        }
        s.pack_files.insert(name, data);
    });
}

/// The pack's files are in (or there are none: an empty pack).
#[no_mangle]
pub extern "C" fn wl3_pack_done(any: u32) {
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        if any == 0 {
            s.pack_files.clear();
        }
        s.remake_textures();
    });
}

/// The page's shape (its width over its height) and its display's refresh rate.
#[no_mangle]
pub extern "C" fn wl3_display(aspect: f32, refresh: f32) {
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        s.aspect = aspect.max(0.1);
        s.refresh = refresh;
    });
}

/// A setting the page applies itself: 0 show_fps, 1 fast_forward, 2 volume (0–100), 3 touch
/// (0 auto, 1 on, 2 off), 4 fullscreen, 5 menu, 6 gamepad (0 positional, 1 labels).
#[no_mangle]
pub extern "C" fn wl3_setting(which: u32) -> i32 {
    SHELL.with(|s| {
        let set = &s.borrow().settings;
        match which {
            0 => i32::from(set.show_fps),
            1 => i32::from(set.fast_forward),
            2 => set.volume.min(100) as i32,
            3 => match set.touch {
                Touch::Auto => 0,
                Touch::On => 1,
                Touch::Off => 2,
            },
            4 => i32::from(set.fullscreen),
            5 => i32::from(set.menu),
            6 => i32::from(set.gamepad == PadLayout::Labels),
            _ => 0,
        }
    })
}

/// The page left or entered full screen itself (Escape, its button).
#[no_mangle]
pub extern "C" fn wl3_set_fullscreen(on: u32) {
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        s.settings.fullscreen = on != 0;
        if let Some(m) = &mut s.menu {
            m.settings.fullscreen = on != 0;
        }
    });
}

/// The menu: 0 opens or closes it (when the settings allow it), 1–6 up, down, left, right,
/// confirm, back. Returns bits: 1 it is open, 2 a setting changed, 4 save the settings, 8 the
/// pack changed (the page then gives its files).
#[no_mangle]
pub extern "C" fn wl3_menu(cmd: u32) -> u32 {
    let mut out = 0;
    let mut changed = false;
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        let pack_before = s.settings.pack.clone();
        let tiles_before = (s.settings.tiles.clone(), s.settings.font);
        match cmd {
            0 => {
                s.menu = match s.menu.take() {
                    Some(_) => None,
                    None if s.settings.menu => {
                        let mut m = Menu::with_items(s.settings.clone(), &ITEMS);
                        m.packs = s.packs.clone();
                        Some(m)
                    }
                    None => None,
                };
            }
            1..=6 => {
                let press = [
                    Press::Up,
                    Press::Down,
                    Press::Left,
                    Press::Right,
                    Press::Confirm,
                    Press::Back,
                ][cmd as usize - 1];
                if let Some(m) = &mut s.menu {
                    match m.press(press) {
                        Outcome::Stay => {}
                        Outcome::Changed(_) => {
                            // Everything takes effect at once here.
                            m.restart = false;
                            s.settings = m.settings.clone();
                            changed = true;
                            out |= 2;
                        }
                        Outcome::Close { save } => {
                            if save {
                                out |= 4;
                            }
                            s.menu = None;
                        }
                    }
                }
            }
            _ => {}
        }
        if changed && s.settings.pack != pack_before {
            out |= 8;
        }
        if changed && (s.settings.tiles.clone(), s.settings.font) != tiles_before {
            s.remake_textures();
        }
        if s.menu.is_some() {
            out |= 1;
        }
    });
    if changed {
        apply_to_machine();
    }
    out
}

/// A rectangle `pw` × `ph` fitted into the page's `ow` × `oh` pixels (whole multiples with
/// `integer_scale`), centred: x, y, width, height.
fn fit(ow: f32, oh: f32, pw: f32, ph: f32, whole: bool) -> [f32; 4] {
    let mut s = (ow / pw).min(oh / ph);
    if whole && s >= 1.0 {
        s = s.floor();
    }
    let (w, h) = (pw * s, ph * s);
    [((ow - w) / 2.0).floor(), ((oh - h) / 2.0).floor(), w, h]
}

fn rgba(px: &[u32], out: &mut Vec<u8>) {
    out.clear();
    out.reserve(px.len() * 4);
    for &p in px {
        out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, 255]);
    }
}

/// Lays out one picture for the page's `ow` × `oh` pixels, `t` (0..1) of the way from the frame
/// before to this one. The scene ([`wl3_scene`], floats): 0–1 the base picture's size (its
/// RGBA at [`wl3_base`]), 2–5 the part of it shown (x, y, w, h, fractional), 6–9 where (x, y,
/// w, h), 10 whether to draw it, 11–14 where tiles may draw (the clip), 15 the quads (their
/// corners at [`wl3_corners`]: x, y, u, v four a quad), 16 the uploads ([`wl3_uploads`]: a slot
/// as u32, then a slot's side squared of RGBA, each: [`wl3_atlas_size`], which may change with
/// the size drawn at), 17 whether the menu shows ([`wl3_menu_pixels`],
/// 160 × 144 RGBA), 18–21 where. Returns the scene's length.
#[no_mangle]
pub extern "C" fn wl3_present(t: f32, ow: f32, oh: f32) -> usize {
    SHELL.with(|s| {
        let s = &mut *s.borrow_mut();
        let whole = s.settings.integer_scale;
        let picture_rect = fit(ow, oh, SCREEN_W as f32, SCREEN_H as f32, whole);
        let mut out = std::mem::take(&mut s.out);
        let (bw, bh, src, dst, inner, view_whole, clip, layer);
        match &s.wide {
            Some(w) => {
                let m = s.margin();
                let (sw, sh) = (w.width - 2 * m, w.height - 2 * m);
                let all = fit(ow, oh, sw as f32, sh as f32, whole);
                let (ox, oy) = s.step.map_or((0.0, 0.0), |d| step_offset(d, t));
                let src_r = [m as f32 + ox, m as f32 + oy, sw as f32, sh as f32];
                let k = all[2] / sw as f32;
                inner = [
                    all[0] + (w.inner_x as f32 - src_r[0]) * k,
                    all[1] + (w.inner_y as f32 - src_r[1]) * k,
                    SCREEN_W as f32 * k,
                    SCREEN_H as f32 * k,
                ];
                view_whole = [
                    all[0] - src_r[0] * k,
                    all[1] - src_r[1] * k,
                    w.width as f32 * k,
                    w.height as f32 * k,
                ];
                (bw, bh, src, dst, clip) = (w.width, w.height, src_r, all, all);
                match (&s.obj_steps, &w.objects) {
                    (Some(steps), Some(o)) => moved(w, o, steps, t, &mut out.base),
                    _ => rgba(&w.pixels, &mut out.base),
                }
                layer = w
                    .tiles
                    .as_ref()
                    .filter(|l| l.valid)
                    .map(|l| (l, view_whole));
            }
            None => {
                (bw, bh) = (SCREEN_W, SCREEN_H);
                src = [0.0, 0.0, SCREEN_W as f32, SCREEN_H as f32];
                (dst, inner, clip) = (picture_rect, picture_rect, picture_rect);
                rgba(&s.picture, &mut out.base);
                layer = None;
            }
        }
        // The view's own tile layer covers all of it, else the screen's the middle.
        let frame = layer.or_else(|| s.tiles.as_ref().map(|t| (t, inner)));
        out.uploads.clear();
        out.corners.clear();
        let mut quads = 0;
        let mut uploads = 0;
        let mut draw_base = true;
        if let (Some((f, at)), Some(textures)) = (frame, s.textures.as_mut()) {
            // Textures made at the size they are shown at (a screen pixel's size, rounded up), at
            // most 8: the page smooths on one thread, and a new screen at 15 (4K) would stall it
            // for a few hundred milliseconds; the GPU enlarges the rest.
            textures.set_factor(Textures::factor_for(at[2] / f.width as f32).min(BROWSER_FACTOR));
            let p = s.atlas.prepare(f, textures);
            for (slot, tex) in &p.uploads {
                out.uploads.extend_from_slice(&slot.to_le_bytes());
                for px in &tex.pixels {
                    out.uploads.extend_from_slice(px);
                }
            }
            for c in s
                .atlas
                .corners(&p.quads, (at[0], at[1], at[2], at[3]), f.width, f.height)
            {
                out.corners.extend_from_slice(&c);
            }
            quads = p.quads.len();
            uploads = p.uploads.len();
            // Without a wider view the tiles are the whole picture.
            draw_base = s.wide.is_some();
        }
        let menu = match &s.menu {
            Some(m) => {
                out.menu.clear();
                for p in m.draw() {
                    out.menu.extend_from_slice(&p);
                }
                true
            }
            None => false,
        };
        out.scene.clear();
        out.scene.extend([bw as f32, bh as f32]);
        out.scene.extend(src);
        out.scene.extend(dst);
        out.scene.push(f32::from(u8::from(draw_base)));
        out.scene.extend(clip);
        out.scene.push(quads as f32);
        out.scene.push(uploads as f32);
        out.scene.push(f32::from(u8::from(menu)));
        out.scene.extend(picture_rect);
        let n = out.scene.len();
        s.out = out;
        n
    })
}

/// The wider view with each object moved back by the part of its step still to come at `t`.
fn moved(w: &Wide, o: &Objects, steps: &[(i32, i32); 40], t: f32, out: &mut Vec<u8>) {
    let mut offsets = [(0, 0); 40];
    for (off, &d) in offsets.iter_mut().zip(steps) {
        let (x, y) = step_offset(d, t);
        *off = (x.round() as i32, y.round() as i32);
    }
    let mut picture = vec![0u32; SCREEN_W * SCREEN_H];
    o.compose(&offsets, &mut picture);
    let mut px = w.pixels.clone();
    for y in 0..SCREEN_H {
        let at = (w.inner_y + y) * w.width + w.inner_x;
        px[at..at + SCREEN_W].copy_from_slice(&picture[y * SCREEN_W..][..SCREEN_W]);
    }
    rgba(&px, out);
}

#[no_mangle]
pub extern "C" fn wl3_scene() -> *const f32 {
    SHELL.with(|s| s.borrow().out.scene.as_ptr())
}

#[no_mangle]
pub extern "C" fn wl3_base() -> *const u8 {
    SHELL.with(|s| s.borrow().out.base.as_ptr())
}

#[no_mangle]
pub extern "C" fn wl3_uploads() -> *const u8 {
    SHELL.with(|s| s.borrow().out.uploads.as_ptr())
}

#[no_mangle]
pub extern "C" fn wl3_corners() -> *const f32 {
    SHELL.with(|s| s.borrow().out.corners.as_ptr())
}

#[no_mangle]
pub extern "C" fn wl3_menu_pixels() -> *const u8 {
    SHELL.with(|s| s.borrow().out.menu.as_ptr())
}

/// The atlas's side and a slot's, for the page's texture: asked after every [`wl3_present`],
/// since a new size drawn at makes textures of another size (the page then makes its texture
/// again before the uploads).
#[no_mangle]
pub extern "C" fn wl3_atlas_size() -> u32 {
    SHELL.with(|s| {
        let s = s.borrow();
        (s.atlas.size() as u32) << 16 | s.atlas.slot() as u32
    })
}
