// SPDX-License-Identifier: MIT
//! The SDL3 window: the picture as a streaming texture scaled by SDL's renderer (whichever GPU
//! API it picks: Vulkan, Direct3D 12, Metal, OpenGL), keyboard, gamepads and touch, the sound as
//! an audio stream, and pacing.
//!
//! Pacing: with vsync on and a display near 60 Hz the display's refresh paces the game (smooth,
//! no tearing); otherwise the clock does, at 59.7275 frames a second. Either way the sound never
//! runs dry or piles up: the stream's playback rate is nudged (at most one percent) by how much is
//! queued, so the two clocks may differ.

use crate::menu::{Effect, Outcome, Press};
use crate::settings::{PadLayout, Settings, Touch};
use crate::tiles::{self, Textures};
use crate::{
    button, touch, Host, Input, Options, Picture, AUDIO_RATE, FRAME_NANOS, SCREEN_H, SCREEN_W,
};
use rc_hw::tiles::TileFrame;
use rc_hw::wide::Wide;
use sdl3_sys::everything::*;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Window {
    window: *mut SDL_Window,
    renderer: *mut SDL_Renderer,
    texture: *mut SDL_Texture,
    /// The wider view's texture and its size (docs/PLAN.md M6c), made when first needed.
    wide_texture: *mut SDL_Texture,
    wide_size: (usize, usize),
    /// The display's refresh rate (0 when unknown), and the camera's place last frame (for
    /// `interpolate`).
    refresh: f32,
    last_origin: Option<(i32, i32)>,
    /// The view's top left in the world last frame (moves as the camera does unless the view
    /// keeps inside a room's sides).
    last_view_origin: Option<(i32, i32)>,
    /// The objects of the frame before (OAM), to move each between frames, and a picture to
    /// compose the moved objects into.
    last_oam: Option<([u8; 160], rc_hw::objects::Anchors)>,
    moved: Vec<u32>,
    /// The screen with its objects moved between two places, [`MOVED_SCALE`] times finer, and
    /// whether this picture draws it over the view.
    moved_texture: *mut SDL_Texture,
    moved_shown: bool,
    /// Each object's offset in this picture, for the tiles' object quads.
    moved_offsets: Option<[(f32, f32); 40]>,
    /// Null when no audio device could be opened: the game runs silently then.
    audio: *mut SDL_AudioStream,
    gamepads: Vec<(SDL_JoystickID, *mut SDL_Gamepad)>,
    /// The device's own vibrator (a phone's, through SDL's haptics), opened at the first rumble
    /// without a gamepad on a touch screen; null when there is none.
    vibrator: *mut SDL_Haptic,
    vibrator_tried: bool,
    /// Fast forward held at the last frame (no rumble then).
    fast: bool,
    /// Fingers on the screen: id to position in output pixels.
    fingers: BTreeMap<SDL_FingerID, (f32, f32)>,
    touch_seen: bool,
    /// The on-screen pad's buttons at the last events, for presses that open and work the menu.
    touch_last: u8,
    /// A finger on the menu's button at the last events.
    menu_tap_last: bool,
    /// Rewind held at the last frame (the button lit).
    rewinding: bool,
    keys: [Vec<SDL_Scancode>; 10],
    options: Options,
    fullscreen: bool,
    quit: bool,
    next: Instant,
    /// Pacing by vsync (the display runs near 60 Hz).
    vsync_paced: bool,
    previous: Box<Picture>,
    blended: Box<Picture>,
    volume: f32,
    /// Tiles as textures: the atlas, where each tile sits in it, and where textures come from.
    atlas: *mut SDL_Texture,
    /// The atlas texture's side (it is made again when the atlas changes its size).
    atlas_size: usize,
    tile_atlas: crate::atlas::Atlas,
    /// The threads that smooth what a frame's own time does not (and the cache on disk), made
    /// when textures are first smoothed.
    smoother: Option<crate::background::Pool>,
    /// The developer menu's way into a level, for the next frame's input.
    teleport: Option<crate::Teleport>,
    edit: Option<crate::DevEdit>,
    /// The game drives itself: no pacing (`Host::hurry`).
    hurry: bool,
    /// The quads prepared for this frame (the frame's number, the textures' side, the tile
    /// layer's address): the pictures between two frames draw them again, only moved.
    prepared: Vec<(tiles::Quad, u32)>,
    prepared_for: Option<(u64, usize, usize)>,
    textures: Option<Textures>,
    /// `RC_WINDOW_SHOT=file.png@N`: the window's picture of frame N (checking the renderer).
    shot: Option<(u64, String)>,
    frames: u64,
    /// `RC_INPUT`: scripted presses, as headless (tests of the window).
    script: Vec<(u64, u8, u64)>,
    /// `RC_TELEPORT=L[n]@N` (or `golf@N`): as the developer menu, at frame N.
    script_teleport: Option<(u64, crate::Teleport)>,
    /// The settings menu while it is open (F1, or Back and Start), and its texture.
    menu: Option<crate::menu::Menu>,
    menu_texture: *mut SDL_Texture,
    /// `RC_MENU=N`: the menu opens at frame N (checking it with `RC_WINDOW_SHOT`).
    menu_at: Option<u64>,
    /// `RC_WINDOW_RESIZE=WxH@N`: the window made that size at frame N, as a player drags it.
    resize_at: Option<(u64, i32, i32)>,
    /// `show_fps`: the game's frames since `fps_since`, the last rate measured, its texture.
    fps_frames: u32,
    fps_since: Instant,
    fps: f32,
    fps_texture: *mut SDL_Texture,
    /// The display's refresh measured: when the last picture was presented, whether the next
    /// follows it directly (vsync waited for, no sleep between), and the gaps so measured.
    present_at: Option<Instant>,
    measure_next: bool,
    present_gaps: Vec<f32>,
    /// The frame rate asked of Android for the window's surface, and for which surface.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    rate_asked: (usize, u32),
    /// `music = instruments`: the SoundFont's instruments, loaded when first asked for; none
    /// found (or it would not load): the original plays.
    instruments: Option<crate::music::Instruments>,
    music_failed: bool,
}

/// The atlas texture's side until the first frame with tiles sets it.
const ATLAS_START: usize = 1024;

/// The view's margin beyond what is shown when `interpolate` is on (world pixels): the most the
/// camera may move in a frame and still be drawn smoothly.
const MARGIN: usize = 8;

/// How much finer than the screen's pixels objects are placed between two frames (a quarter
/// pixel: half a pixel at 60 Hz, quarters at 120 Hz).
const MOVED_SCALE: usize = 4;

fn error(what: &str) -> String {
    // SAFETY: SDL_GetError returns a valid, NUL-terminated string owned by SDL.
    let msg = unsafe { CStr::from_ptr(SDL_GetError()) };
    format!("{what}: {}", msg.to_string_lossy())
}

fn scancode(name: &str) -> SDL_Scancode {
    let Ok(c) = CString::new(name) else {
        return SDL_SCANCODE_UNKNOWN;
    };
    // SAFETY: a NUL-terminated name; SDL returns UNKNOWN for names it does not know.
    unsafe { SDL_GetScancodeFromName(c.as_ptr()) }
}

impl Window {
    pub fn open(options: &Options) -> Result<Window, String> {
        let set = &options.settings;
        let title = CString::new(options.title.as_str()).map_err(|e| e.to_string())?;
        let scale = set.scale.max(1) as i32;
        // SAFETY: plain SDL calls in the documented order; every pointer is checked before use
        // and owned by the returned Window, which destroys them in Drop.
        unsafe {
            // Android's back button as a key (AC_BACK: the menu), not the end of the app.
            if cfg!(target_os = "android") {
                SDL_SetHint(SDL_HINT_ANDROID_TRAP_BACK_BUTTON, c"1".as_ptr());
            }
            if !SDL_Init(SDL_INIT_VIDEO | SDL_INIT_GAMEPAD) {
                return Err(error("SDL_Init"));
            }
            let mut flags = SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY;
            // Android: always the whole screen (SDL hides the system bars, sticky immersive,
            // only for a fullscreen window); the Switch has nothing else.
            if set.fullscreen || cfg!(any(target_os = "android", target_os = "horizon")) {
                flags |= SDL_WINDOW_FULLSCREEN;
            }
            // The view's shape (wider for `view`, larger for `zoom`) at the original's scale.
            let (vw, vh) = set.view_size(SCREEN_W as f32 / SCREEN_H as f32);
            let zoom = set.zoom.clamp(50, 100) as i32;
            let window = SDL_CreateWindow(
                title.as_ptr(),
                vw as i32 * scale * zoom / 100,
                vh as i32 * scale * zoom / 100,
                flags,
            );
            if window.is_null() {
                return Err(error("SDL_CreateWindow"));
            }
            let renderer = SDL_CreateRenderer(window, std::ptr::null());
            if renderer.is_null() {
                return Err(error("SDL_CreateRenderer"));
            }
            let texture = SDL_CreateTexture(
                renderer,
                SDL_PIXELFORMAT_XRGB8888,
                SDL_TEXTUREACCESS_STREAMING,
                SCREEN_W as i32,
                SCREEN_H as i32,
            );
            if texture.is_null() {
                return Err(error("SDL_CreateTexture"));
            }
            SDL_SetTextureScaleMode(texture, SDL_SCALEMODE_NEAREST);
            SDL_SetRenderDrawBlendMode(renderer, SDL_BLENDMODE_BLEND);

            // Vsync paces only where the display runs close to the Game Boy's 59.73 Hz.
            let mode = SDL_GetCurrentDisplayMode(SDL_GetDisplayForWindow(window));
            let refresh = if mode.is_null() {
                0.0
            } else {
                (*mode).refresh_rate
            };
            let vsync_paced = set.vsync && (58.5..=61.5).contains(&refresh);
            if set.interpolate {
                if set.vsync && refresh >= 70.0 {
                    eprintln!("interpolate: pictures between frames at {refresh:.0} Hz");
                } else {
                    eprintln!(
                        "interpolate: each frame half way from the one before ({refresh:.0} Hz)"
                    );
                }
            }
            SDL_SetRenderVSync(renderer, i32::from(set.vsync));

            let mut audio = std::ptr::null_mut();
            if SDL_InitSubSystem(SDL_INIT_AUDIO) {
                let spec = SDL_AudioSpec {
                    format: SDL_AUDIO_S16,
                    channels: 2,
                    freq: AUDIO_RATE as i32,
                };
                audio = SDL_OpenAudioDeviceStream(
                    SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK,
                    &spec,
                    None,
                    std::ptr::null_mut(),
                );
                if audio.is_null() {
                    eprintln!("{}", error("no sound: SDL_OpenAudioDeviceStream"));
                } else {
                    SDL_ResumeAudioStreamDevice(audio);
                }
            }
            let mode = set.tile_mode();
            let mut atlas = std::ptr::null_mut();
            if mode != tiles::Mode::Off {
                atlas = SDL_CreateTexture(
                    renderer,
                    SDL_PIXELFORMAT_RGBA32,
                    SDL_TEXTUREACCESS_STATIC,
                    ATLAS_START as i32,
                    ATLAS_START as i32,
                );
                if atlas.is_null() {
                    eprintln!("{}", error("tiles as textures off: SDL_CreateTexture"));
                } else {
                    SDL_SetTextureScaleMode(atlas, SDL_SCALEMODE_NEAREST);
                    SDL_SetTextureBlendMode(atlas, SDL_BLENDMODE_BLEND);
                }
            }
            let textures = (!atlas.is_null()).then(|| {
                let mut t = Textures::new(
                    mode,
                    options.pack_dir.as_deref(),
                    if set.dump_tiles {
                        options.dump_dir.as_deref()
                    } else {
                        None
                    },
                );
                if set.font {
                    t.use_outline_font();
                }
                t
            });
            let keys = std::array::from_fn(|i| {
                set.keys[i]
                    .split(',')
                    .map(|k| scancode(k.trim()))
                    .filter(|&s| s != SDL_SCANCODE_UNKNOWN)
                    .collect()
            });
            let mut window = Window {
                window,
                renderer,
                texture,
                wide_texture: std::ptr::null_mut(),
                wide_size: (0, 0),
                refresh,
                last_origin: None,
                last_view_origin: None,
                last_oam: None,
                moved: Vec::new(),
                moved_texture: std::ptr::null_mut(),
                moved_shown: false,
                moved_offsets: None,
                audio,
                gamepads: Vec::new(),
                vibrator: std::ptr::null_mut(),
                vibrator_tried: false,
                fast: false,
                fingers: BTreeMap::new(),
                touch_seen: false,
                touch_last: 0,
                menu_tap_last: false,
                rewinding: false,
                keys,
                options: options.clone(),
                fullscreen: set.fullscreen,
                quit: false,
                next: Instant::now(),
                vsync_paced,
                previous: Box::new([0; SCREEN_W * SCREEN_H]),
                blended: Box::new([0; SCREEN_W * SCREEN_H]),
                volume: set.volume.min(100) as f32 / 100.0,
                atlas,
                atlas_size: ATLAS_START,
                tile_atlas: Default::default(),
                smoother: None,
                teleport: None,
                edit: None,
                hurry: false,
                prepared: Vec::new(),
                prepared_for: None,
                textures,
                shot: std::env::var("RC_WINDOW_SHOT").ok().and_then(|v| {
                    let (path, n) = v.rsplit_once('@')?;
                    Some((n.parse().ok()?, path.to_string()))
                }),
                frames: 0,
                script: crate::null::scripted_input(),
                script_teleport: std::env::var("RC_TELEPORT")
                    .ok()
                    .and_then(|v| crate::null::parse_teleport(&v)),
                menu: None,
                menu_texture: std::ptr::null_mut(),
                menu_at: std::env::var("RC_MENU").ok().and_then(|n| n.parse().ok()),
                resize_at: std::env::var("RC_WINDOW_RESIZE").ok().and_then(|v| {
                    let (size, n) = v.rsplit_once('@')?;
                    let (w, h) = size.split_once('x')?;
                    Some((n.parse().ok()?, w.parse().ok()?, h.parse().ok()?))
                }),
                fps_frames: 0,
                fps_since: Instant::now(),
                fps: 0.0,
                fps_texture: std::ptr::null_mut(),
                present_at: None,
                measure_next: false,
                present_gaps: Vec::new(),
                rate_asked: (0, 0),
                instruments: None,
                music_failed: false,
            };
            window.load_music();
            Ok(window)
        }
    }

    /// The SoundFont's instruments, when `music = instruments` asks for them and they are not
    /// loaded yet (once: a SoundFont missing is said once).
    fn load_music(&mut self) {
        if !self.options.settings.instruments() || self.instruments.is_some() || self.music_failed {
            return;
        }
        let user = self
            .options
            .settings_dir
            .clone()
            .unwrap_or_else(crate::user_dir);
        let pack = self.options.pack_dir.clone();
        let path = crate::music::find_soundfont(&user, pack.as_deref());
        if path.is_none() && self.options.soundfont.is_empty() {
            eprintln!(
                "music = instruments: no SoundFont (.sf2) in {}: the original plays",
                user.join(crate::music::DIR).display()
            );
            self.music_failed = true;
            return;
        }
        let map = crate::music::load_map(Some(&user), pack.as_deref(), self.options.music_map);
        let t0 = Instant::now();
        // The player's SoundFont, else the game's own.
        let loaded = match &path {
            Some(p) => crate::music::Instruments::load(p, map),
            None => crate::music::Instruments::new(self.options.soundfont, map),
        };
        match loaded {
            Ok(i) => {
                eprintln!(
                    "music: {} ({} ms)",
                    path.as_ref()
                        .map_or("the built-in SoundFont".into(), |p| p.display().to_string()),
                    t0.elapsed().as_millis()
                );
                self.instruments = Some(i);
            }
            Err(e) => {
                eprintln!("music = instruments: {e}: the original plays");
                self.music_failed = true;
            }
        }
    }

    fn output_size(&self) -> (f32, f32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: the renderer is alive; SDL writes the two ints.
        unsafe { SDL_GetRenderOutputSize(self.renderer, &mut w, &mut h) };
        (w.max(1) as f32, h.max(1) as f32)
    }

    /// Where the picture goes in the output: as large as fits with its proportions, or in whole
    /// multiples.
    fn picture_rect(&self) -> SDL_FRect {
        self.rect_for(SCREEN_W, SCREEN_H)
    }

    /// Where `pw × ph` pixels go in the output, as [`Window::picture_rect`].
    fn rect_for(&self, pw: usize, ph: usize) -> SDL_FRect {
        let (w, h) = self.output_size();
        let (pw, ph) = (pw as f32, ph as f32);
        let mut s = (w / pw).min(h / ph);
        if self.options.settings.integer_scale && s >= 1.0 {
            s = s.floor();
        }
        let (dw, dh) = (pw * s, ph * s);
        SDL_FRect {
            x: ((w - dw) / 2.0).floor(),
            y: ((h - dh) / 2.0).floor(),
            w: dw,
            h: dh,
        }
    }

    /// The wider view into its texture.
    fn upload_wide(&mut self, w: &Wide) {
        self.upload_pixels(w.width, w.height, &w.pixels);
    }

    /// `width × height` pixels into the wider view's texture (made again when the size changed).
    fn upload_pixels(&mut self, width: usize, height: usize, pixels: &[u32]) {
        // SAFETY: the renderer is alive; the texture is made for, and filled with, exactly
        // `width × height` XRGB8888 pixels.
        unsafe {
            if self.wide_size != (width, height) || self.wide_texture.is_null() {
                if !self.wide_texture.is_null() {
                    SDL_DestroyTexture(self.wide_texture);
                }
                self.wide_texture = SDL_CreateTexture(
                    self.renderer,
                    SDL_PIXELFORMAT_XRGB8888,
                    SDL_TEXTUREACCESS_STREAMING,
                    width as i32,
                    height as i32,
                );
                if self.wide_texture.is_null() {
                    return;
                }
                SDL_SetTextureScaleMode(self.wide_texture, SDL_SCALEMODE_NEAREST);
                self.wide_size = (width, height);
            }
            SDL_UpdateTexture(
                self.wide_texture,
                std::ptr::null(),
                pixels.as_ptr().cast(),
                (width * 4) as i32,
            );
        }
    }

    /// The screen with each object moved back by the part of its step (relative to the view)
    /// still to come at `t`, on a grid [`MOVED_SCALE`] times finer, drawn over the view's screen.
    fn upload_moved(&mut self, o: &rc_hw::objects::Objects, steps: &[(i32, i32); 40], t: f32) {
        let mut offsets = [(0.0, 0.0); 40];
        for (off, &d) in offsets.iter_mut().zip(steps) {
            *off = rc_hw::wide::step_offset(d, t);
        }
        self.moved_offsets = Some(offsets);
        // Tiles as textures move the objects' quads themselves.
        if self.textures.is_some() {
            return;
        }
        let (w, h) = (SCREEN_W * MOVED_SCALE, SCREEN_H * MOVED_SCALE);
        self.moved.resize(w * h, 0);
        o.compose_scaled(&offsets, MOVED_SCALE, &mut self.moved);
        // SAFETY: the renderer is alive; the texture is made for, and filled with, `w × h`
        // XRGB8888 pixels.
        unsafe {
            if self.moved_texture.is_null() {
                self.moved_texture = SDL_CreateTexture(
                    self.renderer,
                    SDL_PIXELFORMAT_XRGB8888,
                    SDL_TEXTUREACCESS_STREAMING,
                    w as i32,
                    h as i32,
                );
                if self.moved_texture.is_null() {
                    return;
                }
                SDL_SetTextureScaleMode(self.moved_texture, SDL_SCALEMODE_NEAREST);
            }
            SDL_UpdateTexture(
                self.moved_texture,
                std::ptr::null(),
                self.moved.as_ptr().cast(),
                (w * 4) as i32,
            );
        }
        self.moved_shown = true;
    }

    /// The margin the view has beyond what is shown, for moving it between frames.
    fn margin(&self) -> usize {
        if self.options.settings.interpolate {
            MARGIN
        } else {
            0
        }
    }

    /// Whether the camera's and the objects' motion is smoothed (`interpolate`).
    fn interpolating(&self) -> bool {
        self.options.settings.interpolate
    }

    /// Whether pictures are drawn between frames: a display that refreshes faster than the game,
    /// waited for by vsync. Else each frame is drawn once, half way from the frame before (a
    /// step of 1 and 2 pixels in turn shows as 1.5 each, one every other frame as half a pixel
    /// each).
    fn between_frames(&self) -> bool {
        self.options.settings.vsync && self.refresh >= 70.0
    }

    /// Draws the wider view as large as fits, the part shown moved by `offset` world pixels (at
    /// most the margin); returns where the picture is, the rectangle shown, and where the whole
    /// view (with its margin) lies.
    fn draw_wide(&mut self, w: &Wide, offset: (f32, f32)) -> (SDL_FRect, SDL_FRect, SDL_FRect) {
        if self.wide_texture.is_null() {
            let r = self.picture_rect();
            return (r, r, r);
        }
        let m = self.margin();
        let (sw, sh) = (w.width - 2 * m, w.height - 2 * m);
        let all = self.rect_for(sw, sh);
        let src = SDL_FRect {
            x: m as f32 + offset.0,
            y: m as f32 + offset.1,
            w: sw as f32,
            h: sh as f32,
        };
        // SAFETY: the renderer and texture are alive.
        unsafe { SDL_RenderTexture(self.renderer, self.wide_texture, &src, &all) };
        let s = all.w / sw as f32;
        let inner = SDL_FRect {
            x: all.x + (w.inner_x as f32 - src.x) * s,
            y: all.y + (w.inner_y as f32 - src.y) * s,
            w: SCREEN_W as f32 * s,
            h: SCREEN_H as f32 * s,
        };
        let whole = SDL_FRect {
            x: all.x - src.x * s,
            y: all.y - src.y * s,
            w: w.width as f32 * s,
            h: w.height as f32 * s,
        };
        (inner, all, whole)
    }

    /// One picture on the display: the view moved by `offset`, the tiles if drawn, the touch
    /// pad; `shot`: the one `RC_WINDOW_SHOT` may take.
    fn render(
        &mut self,
        tile_frame: Option<&TileFrame>,
        wide: Option<&Wide>,
        offset: (f32, f32),
        touched: u8,
        shot: bool,
    ) {
        // SAFETY: the renderer and textures are alive.
        unsafe {
            SDL_SetRenderDrawColor(self.renderer, 0, 0, 0, 255);
            SDL_RenderClear(self.renderer);
        }
        let (mut dst, clip, whole) = match wide {
            // The wider view first; the picture's place in it is where tiles go, if drawn.
            Some(w) => self.draw_wide(w, offset),
            None => {
                let r = self.picture_rect();
                (r, r, r)
            }
        };
        // The view's own tile layer, when it has one, covers all of it; else the screen's
        // covers the middle.
        let mut tile_frame = tile_frame;
        if let Some(t) = wide.and_then(|w| w.tiles.as_ref()).filter(|t| t.valid) {
            if !self.wide_texture.is_null() {
                tile_frame = Some(t);
                dst = whole;
            }
        }
        match tile_frame {
            Some(f) if f.valid && self.textures.is_some() => {
                let rect = SDL_Rect {
                    x: clip.x.round() as i32,
                    y: clip.y.round() as i32,
                    w: clip.w.round() as i32,
                    h: clip.h.round() as i32,
                };
                // Without a wider view under them, the plain picture: it shows where a tile's
                // texture is still to be made (a new screen smoothed over a few frames).
                if wide.is_none() {
                    // SAFETY: the renderer and texture are alive.
                    unsafe {
                        SDL_RenderTexture(self.renderer, self.texture, std::ptr::null(), &dst)
                    };
                }
                // SAFETY: the renderer is alive; the clip keeps moved tiles inside the view.
                unsafe { SDL_SetRenderClipRect(self.renderer, &rect) };
                self.draw_tiles(f, &dst);
                unsafe { SDL_SetRenderClipRect(self.renderer, std::ptr::null()) };
            }
            _ if wide.is_some() => {
                // The screen with its objects between two places, over the view's screen.
                if self.moved_shown && !self.moved_texture.is_null() {
                    let rect = SDL_Rect {
                        x: clip.x.round() as i32,
                        y: clip.y.round() as i32,
                        w: clip.w.round() as i32,
                        h: clip.h.round() as i32,
                    };
                    // SAFETY: the renderer and texture are alive.
                    unsafe {
                        SDL_SetRenderClipRect(self.renderer, &rect);
                        SDL_RenderTexture(
                            self.renderer,
                            self.moved_texture,
                            std::ptr::null(),
                            &dst,
                        );
                        SDL_SetRenderClipRect(self.renderer, std::ptr::null());
                    }
                }
            }
            // SAFETY: the renderer and texture are alive.
            _ => unsafe {
                SDL_RenderTexture(self.renderer, self.texture, std::ptr::null(), &dst);
            },
        }
        if self.options.settings.show_fps {
            self.draw_fps();
        }
        if self.menu.is_some() {
            self.draw_menu();
        }
        // Over the menu too: on a touch screen the pad works it and the button closes it.
        if self.touch_shown() {
            self.draw_touch(touched);
        }
        if shot && self.shot.as_ref().is_some_and(|(n, _)| *n == self.frames) {
            self.save_shot();
        }
        // SAFETY: as above.
        unsafe { SDL_RenderPresent(self.renderer) };
        self.presented();
    }

    /// After a present: the display's refresh measured where the
    /// present followed the last one directly (Android reports a rate switched to later, as
    /// smoothing asks, only when the surface changes; a display taken for 60 Hz while it runs at
    /// 120 would pace the game twice as fast).
    fn presented(&mut self) {
        let now = Instant::now();
        if let (true, Some(p)) = (self.measure_next, self.present_at) {
            self.present_gaps.push((now - p).as_secs_f32());
        }
        self.present_at = Some(now);
        if self.present_gaps.len() >= 60 {
            let mut g = std::mem::take(&mut self.present_gaps);
            g.sort_by(f32::total_cmp);
            let measured = 1.0 / g[g.len() / 2].max(1e-4);
            if (30.0..=500.0).contains(&measured) && (measured - self.refresh).abs() > 3.0 {
                eprintln!(
                    "display: {measured:.0} Hz measured (reported {:.0} Hz)",
                    self.refresh
                );
                self.refresh = measured;
                self.vsync_paced = self.options.settings.vsync && (58.5..=61.5).contains(&measured);
            }
        }
    }

    /// Android: with smoothing on, asks the system to show the window's surface at 120 Hz (a
    /// phone otherwise keeps a game at 60 unless it asks), else lets it choose; again when the
    /// surface is made anew. `ANativeWindow_setFrameRate` came with Android 11 (before, nothing),
    /// the change strategy with Android 12.
    #[cfg(target_os = "android")]
    fn ask_frame_rate(&mut self) {
        use std::ffi::{c_char, c_int, c_void};
        extern "C" {
            fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
            fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        let rate: f32 = if self.options.settings.interpolate {
            120.0
        } else {
            0.0
        };
        // SAFETY: the window is alive; the property is its ANativeWindow (or null); the symbol,
        // when there, has the NDK's signature.
        unsafe {
            let native = SDL_GetPointerProperty(
                SDL_GetWindowProperties(self.window),
                SDL_PROP_WINDOW_ANDROID_WINDOW_POINTER,
                std::ptr::null_mut(),
            );
            let asked = (native as usize, rate.to_bits());
            if native.is_null() {
                return;
            }
            // Again every ten seconds too: a request made before the window shows may be lost.
            if asked == self.rate_asked && self.frames % 600 != 1 {
                return;
            }
            self.rate_asked = asked;
            let lib = dlopen(c"libandroid.so".as_ptr(), 2);
            if lib.is_null() {
                eprintln!("display: no libandroid");
                return;
            }
            // Android 12 on: the change asked for always (strategy 1), not only where the switch
            // is seamless (the default, which many phones turn down from 60 to 120 Hz).
            let always = dlsym(
                lib,
                c"ANativeWindow_setFrameRateWithChangeStrategy".as_ptr(),
            );
            let r = if !always.is_null() {
                let set: extern "C" fn(*mut c_void, f32, i8, i8) -> i32 =
                    std::mem::transmute(always);
                set(native, rate, 0, 1)
            } else {
                let f = dlsym(lib, c"ANativeWindow_setFrameRate".as_ptr());
                if f.is_null() {
                    eprintln!("display: no frame rate before Android 11");
                    return;
                }
                let set: extern "C" fn(*mut c_void, f32, i8) -> i32 = std::mem::transmute(f);
                set(native, rate, 0)
            };
            eprintln!("display: asked for {rate:.0} Hz ({r})");
        }
    }

    #[cfg(not(target_os = "android"))]
    fn ask_frame_rate(&mut self) {}

    /// Uploads a texture into a slot.
    fn upload(&mut self, s: u32, t: &tiles::Texture) {
        let (x, y) = self.tile_atlas.slot_origin(s);
        let side = self.tile_atlas.slot();
        if t.size != side {
            return;
        }
        let rect = SDL_Rect {
            x: x as i32,
            y: y as i32,
            w: side as i32,
            h: side as i32,
        };
        // SAFETY: `t.pixels` holds side × side RGBA pixels (checked), the rectangle's size.
        unsafe {
            SDL_UpdateTexture(
                self.atlas,
                &rect,
                t.pixels.as_ptr().cast(),
                (side * 4) as i32,
            );
        }
    }

    /// The atlas texture at the atlas's size, made again when that changed (another factor).
    fn fit_atlas_texture(&mut self) -> bool {
        let size = self.tile_atlas.size();
        if size == self.atlas_size && !self.atlas.is_null() {
            return true;
        }
        // SAFETY: the renderer is alive; the old texture is ours and no longer drawn.
        unsafe {
            if !self.atlas.is_null() {
                SDL_DestroyTexture(self.atlas);
            }
            self.atlas = SDL_CreateTexture(
                self.renderer,
                SDL_PIXELFORMAT_RGBA32,
                SDL_TEXTUREACCESS_STATIC,
                size as i32,
                size as i32,
            );
            if self.atlas.is_null() {
                eprintln!("{}", error("tiles as textures: SDL_CreateTexture"));
                return false;
            }
            SDL_SetTextureScaleMode(self.atlas, SDL_SCALEMODE_NEAREST);
            SDL_SetTextureBlendMode(self.atlas, SDL_BLENDMODE_BLEND);
        }
        self.atlas_size = size;
        true
    }

    /// The picture drawn from its tiles: the background's quads, then the objects' over them.
    fn draw_tiles(&mut self, frame: &TileFrame, dst: &SDL_FRect) {
        let Some(textures) = self.textures.as_mut() else {
            return;
        };
        // Textures made at the size they are shown at: a screen pixel's size here, rounded up.
        textures.set_factor(Textures::factor_for(dst.w / frame.width as f32));
        // Once a frame: its quads and the textures they lack (a picture between two frames
        // draws the same quads, moved).
        let key = (
            self.frames,
            textures.slot(),
            std::ptr::from_ref(frame) as usize,
        );
        if self.prepared_for != Some(key) {
            if textures.mode() == tiles::Mode::Smooth && self.smoother.is_none() {
                let cache = Some(crate::user_dir().join(TILE_CACHE));
                let pool = crate::background::Pool::new(
                    crate::background::Pool::threads(),
                    cache.as_deref(),
                );
                eprintln!(
                    "tiles: smoothed on {} more threads, {} textures kept from before",
                    crate::background::Pool::threads(),
                    pool.cached()
                );
                self.smoother = Some(pool);
                self.tile_atlas.in_background();
            }
            if let Some(pool) = &self.smoother {
                for (ticket, t) in pool.finished() {
                    self.tile_atlas.deliver(ticket, t);
                }
            }
            let prepared = self.tile_atlas.prepare(frame, textures);
            if let Some(pool) = &self.smoother {
                let (jobs, stores) = self.tile_atlas.take_jobs();
                pool.submit(jobs, stores, self.tile_atlas.frame());
            }
            if !self.fit_atlas_texture() {
                return;
            }
            for (s, t) in &prepared.uploads {
                self.upload(*s, t);
            }
            self.prepared = prepared.quads;
            self.prepared_for = Some(key);
        }
        let white = SDL_FColor {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let corners = self.tile_atlas.corners_moved(
            &self.prepared,
            (dst.x, dst.y, dst.w, dst.h),
            frame.width,
            frame.height,
            self.moved_offsets.as_ref(),
        );
        let vertices: Vec<SDL_Vertex> = corners
            .iter()
            .map(|&[x, y, u, v]| SDL_Vertex {
                position: SDL_FPoint { x, y },
                color: white,
                tex_coord: SDL_FPoint { x: u, y: v },
            })
            .collect();
        let indices: Vec<i32> = (0..self.prepared.len() as i32)
            .flat_map(|q| {
                let b = q * 4;
                [b, b + 1, b + 2, b, b + 2, b + 3]
            })
            .collect();
        // SAFETY: the vertices and indices are plain data that live through the call.
        unsafe {
            SDL_RenderGeometry(
                self.renderer,
                self.atlas,
                vertices.as_ptr(),
                vertices.len() as i32,
                indices.as_ptr(),
                indices.len() as i32,
            );
        }
    }

    /// The rendered output as PNG (`RC_WINDOW_SHOT`).
    fn save_shot(&self) {
        let Some((_, path)) = &self.shot else { return };
        // SAFETY: SDL returns a surface it allocated (or null); it is converted, read and freed.
        unsafe {
            let raw = SDL_RenderReadPixels(self.renderer, std::ptr::null());
            if raw.is_null() {
                eprintln!("{}", error("RC_WINDOW_SHOT"));
                return;
            }
            let rgba = SDL_ConvertSurface(raw, SDL_PIXELFORMAT_RGBA32);
            SDL_DestroySurface(raw);
            if rgba.is_null() {
                return;
            }
            let (w, h, pitch) = (
                (*rgba).w as usize,
                (*rgba).h as usize,
                (*rgba).pitch as usize,
            );
            let bytes = std::slice::from_raw_parts((*rgba).pixels.cast::<u8>(), pitch * h);
            let mut px = Vec::with_capacity(w * h);
            for y in 0..h {
                for x in 0..w {
                    let o = y * pitch + x * 4;
                    px.push([bytes[o], bytes[o + 1], bytes[o + 2], 255]);
                }
            }
            SDL_DestroySurface(rgba);
            if let Err(e) = std::fs::write(path, crate::png::encode_rgba(w, h, &px)) {
                eprintln!("RC_WINDOW_SHOT: {path}: {e}");
            }
        }
    }

    fn touch_shown(&self) -> bool {
        match self.options.settings.touch {
            Touch::On => true,
            Touch::Off => false,
            Touch::Auto => self.touch_seen,
        }
    }

    fn events(&mut self) {
        // SAFETY: SDL_Event is a plain C union; SDL_PollEvent fills it, and only the member that
        // its type names is read.
        unsafe {
            let mut ev: SDL_Event = std::mem::zeroed();
            while SDL_PollEvent(&mut ev) {
                let ty = SDL_EventType(ev.r#type);
                if ty == SDL_EVENT_QUIT {
                    self.quit = true;
                } else if ty == SDL_EVENT_KEY_DOWN && !ev.key.repeat {
                    let alt = (ev.key.r#mod & SDL_KMOD_ALT) != 0;
                    let sc = ev.key.scancode;
                    // Android's back button opens and closes the menu too.
                    let menu_key = sc == SDL_SCANCODE_F1
                        || (cfg!(target_os = "android") && sc == SDL_SCANCODE_AC_BACK);
                    if menu_key && (self.options.settings.menu || self.menu.is_some()) {
                        self.toggle_menu();
                    } else if self.menu.is_some() {
                        let p = match sc {
                            SDL_SCANCODE_UP => Some(Press::Up),
                            SDL_SCANCODE_DOWN => Some(Press::Down),
                            SDL_SCANCODE_LEFT => Some(Press::Left),
                            SDL_SCANCODE_RIGHT => Some(Press::Right),
                            SDL_SCANCODE_RETURN | SDL_SCANCODE_SPACE => Some(Press::Confirm),
                            SDL_SCANCODE_ESCAPE | SDL_SCANCODE_BACKSPACE => Some(Press::Back),
                            _ => None,
                        };
                        if let Some(p) = p {
                            self.menu_press(p);
                        }
                    } else if cfg!(target_os = "android") {
                        // Always fullscreen there.
                    } else if sc == SDL_SCANCODE_F11 || (alt && sc == SDL_SCANCODE_RETURN) {
                        self.fullscreen = !self.fullscreen;
                        SDL_SetWindowFullscreen(self.window, self.fullscreen);
                    } else if sc == SDL_SCANCODE_ESCAPE && self.fullscreen {
                        self.fullscreen = false;
                        SDL_SetWindowFullscreen(self.window, false);
                    }
                } else if ty == SDL_EVENT_GAMEPAD_BUTTON_DOWN {
                    let b = SDL_GamepadButton(i32::from(ev.gbutton.button));
                    let pad = SDL_GetGamepadFromID(ev.gbutton.which);
                    let held =
                        |x: SDL_GamepadButton| !pad.is_null() && SDL_GetGamepadButton(pad, x);
                    let combo = (b == SDL_GAMEPAD_BUTTON_START && held(SDL_GAMEPAD_BUTTON_BACK))
                        || (b == SDL_GAMEPAD_BUTTON_BACK && held(SDL_GAMEPAD_BUTTON_START));
                    if combo && (self.options.settings.menu || self.menu.is_some()) {
                        self.toggle_menu();
                    } else if self.menu.is_some() {
                        let (a, back) = face_buttons(self.options.settings.gamepad);
                        let p = match b {
                            SDL_GAMEPAD_BUTTON_DPAD_UP => Some(Press::Up),
                            SDL_GAMEPAD_BUTTON_DPAD_DOWN => Some(Press::Down),
                            SDL_GAMEPAD_BUTTON_DPAD_LEFT => Some(Press::Left),
                            SDL_GAMEPAD_BUTTON_DPAD_RIGHT => Some(Press::Right),
                            x if x == a => Some(Press::Confirm),
                            x if x == back => Some(Press::Back),
                            _ => None,
                        };
                        if let Some(p) = p {
                            self.menu_press(p);
                        }
                    }
                } else if ty == SDL_EVENT_GAMEPAD_ADDED {
                    let id = ev.gdevice.which;
                    let pad = SDL_OpenGamepad(id);
                    if !pad.is_null() {
                        self.gamepads.push((id, pad));
                    }
                } else if ty == SDL_EVENT_GAMEPAD_REMOVED {
                    let id = ev.gdevice.which;
                    self.gamepads.retain(|&(i, p)| {
                        if i == id {
                            SDL_CloseGamepad(p);
                        }
                        i != id
                    });
                } else if ty == SDL_EVENT_FINGER_DOWN || ty == SDL_EVENT_FINGER_MOTION {
                    self.touch_seen = true;
                    let (w, h) = self.output_size();
                    let f = ev.tfinger;
                    self.fingers.insert(f.fingerID, (f.x * w, f.y * h));
                } else if ty == SDL_EVENT_FINGER_UP || ty == SDL_EVENT_FINGER_CANCELED {
                    self.fingers.remove(&ev.tfinger.fingerID);
                } else if ty == SDL_EVENT_WINDOW_FOCUS_LOST {
                    self.fingers.clear();
                }
            }
        }
        self.touch_menu();
    }

    /// The on-screen pad and the menu: Start and Select together open and close it (as a
    /// gamepad's Start and Back), and while it is open the pad works it (A confirms, B goes back).
    fn touch_menu(&mut self) {
        let now = self.touch_buttons();
        let (toggle, presses) = touch::menu_presses(self.touch_last, now, self.menu.is_some());
        self.touch_last = now;
        // The menu's own button in the top right corner: a tap opens or closes it.
        let tap = self.menu_button_shown() && {
            let (w, h) = self.output_size();
            let m = touch::menu_button(w, h);
            self.fingers.values().any(|&(x, y)| touch::hits(&m, x, y))
        };
        let tapped = tap && !self.menu_tap_last;
        self.menu_tap_last = tap;
        if (toggle || tapped) && (self.options.settings.menu || self.menu.is_some()) {
            self.toggle_menu();
        }
        for p in presses {
            self.menu_press(p);
        }
    }

    fn toggle_menu(&mut self) {
        self.menu = match self.menu.take() {
            Some(_) => None,
            None => {
                let mut m = crate::menu::Menu::new(self.options.settings.clone());
                m.packs = self.packs();
                m.level_names = self.options.level_names.clone();
                m.soundfont = !self.music_failed;
                Some(m)
            }
        };
    }

    /// The packs to choose from: the folders in `packs/` beside the settings file.
    fn packs(&self) -> Vec<String> {
        let Some(dir) = &self.options.settings_dir else {
            return Vec::new();
        };
        let mut names: Vec<String> = std::fs::read_dir(dir.join("packs"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    }

    /// A press in the menu: changes take effect as far as they can now.
    fn menu_press(&mut self, p: Press) {
        let Some(m) = self.menu.as_mut() else { return };
        match m.press(p) {
            Outcome::Stay => {}
            Outcome::Changed(effect) => {
                let s = m.settings.clone();
                self.apply_settings(&s, effect);
                let found = !self.music_failed;
                if let Some(m) = self.menu.as_mut() {
                    m.soundfont = found;
                }
            }
            Outcome::Close { save } => {
                if save {
                    self.save_settings();
                }
                self.menu = None;
            }
            Outcome::Teleport(t) => {
                // The game module goes there with the next frame's input.
                self.teleport = Some(t);
                self.menu = None;
            }
            // The game module makes it with the next frame's input; the menu stays.
            Outcome::Edit(e) => self.edit = Some(e),
        }
    }

    /// Takes over the menu's settings: what the window reads each frame at once, the window's
    /// size and full screen here; vsync, colours and tiles (a new renderer, the PPU's colours or
    /// tile layer) stay as they are until the next start.
    fn apply_settings(&mut self, s: &Settings, effect: Effect) {
        let live = &mut self.options.settings;
        let keep = (live.vsync, live.colors.clone(), live.tiles.clone());
        let music_was = live.instruments();
        *live = s.clone();
        (live.vsync, live.colors, live.tiles) = keep;
        self.volume = live.volume.min(100) as f32 / 100.0;
        if self.options.settings.instruments() != music_was {
            // Off: what the instruments play ends (the chip plays it all from the next frame);
            // on: from the next note each channel plays.
            if let Some(i) = &mut self.instruments {
                i.silence();
            }
            self.load_music();
        }
        if effect == Effect::Window {
            let set = &self.options.settings;
            let (vw, vh) = set.view_size(SCREEN_W as f32 / SCREEN_H as f32);
            let scale = set.scale.max(1) as i32;
            let zoom = set.zoom.clamp(50, 100) as i32;
            let full = set.fullscreen || cfg!(any(target_os = "android", target_os = "horizon"));
            // SAFETY: the window is alive.
            unsafe {
                if full != self.fullscreen {
                    self.fullscreen = full;
                    SDL_SetWindowFullscreen(self.window, full);
                }
                if !full {
                    SDL_SetWindowSize(
                        self.window,
                        vw as i32 * scale * zoom / 100,
                        vh as i32 * scale * zoom / 100,
                    );
                }
            }
        }
    }

    /// The menu's settings into the file.
    fn save_settings(&self) {
        let (Some(m), Some(dir)) = (&self.menu, &self.options.settings_dir) else {
            return;
        };
        let path = dir.join(crate::settings::FILE);
        if let Err(e) = std::fs::write(&path, m.settings.to_text()) {
            eprintln!("{}: {e}", path.display());
        }
    }

    /// The game's frames a second, measured over half a second.
    fn count_fps(&mut self) {
        self.fps_frames += 1;
        let t = self.fps_since.elapsed().as_secs_f32();
        if t >= 0.5 {
            self.fps = self.fps_frames as f32 / t;
            self.fps_frames = 0;
            self.fps_since = Instant::now();
        }
    }

    /// The frames a second in the window's top left corner, in the menu's letters at the
    /// picture's scale.
    fn draw_fps(&mut self) {
        // The game's frames a second and the display's rate (as measured from the pictures
        // shown).
        const W: usize = 6 * 20 + 3;
        const H: usize = 9;
        let text = format!("{:.0} FPS {:.0} HZ", self.fps, self.refresh);
        let h = H;
        let mut px = vec![[16, 16, 32, 180]; W * H];
        crate::menu::text_in(&mut px, W, 2, 1, &text, [240, 240, 240, 255]);
        let longest = text.len();
        let scale = self.picture_rect().w / SCREEN_W as f32;
        // SAFETY: the renderer is alive; the texture is W × H RGBA, filled with as many pixels.
        unsafe {
            if self.fps_texture.is_null() {
                self.fps_texture = SDL_CreateTexture(
                    self.renderer,
                    SDL_PIXELFORMAT_ABGR8888,
                    SDL_TEXTUREACCESS_STREAMING,
                    W as i32,
                    H as i32,
                );
                if self.fps_texture.is_null() {
                    return;
                }
                SDL_SetTextureScaleMode(self.fps_texture, SDL_SCALEMODE_NEAREST);
                SDL_SetTextureBlendMode(self.fps_texture, SDL_BLENDMODE_BLEND);
            }
            SDL_UpdateTexture(
                self.fps_texture,
                std::ptr::null(),
                px.as_ptr().cast(),
                (W * 4) as i32,
            );
            // As wide as the text, its lines high.
            let w = (6 * longest + 3).min(W) as f32;
            let src = SDL_FRect {
                x: 0.0,
                y: 0.0,
                w,
                h: h as f32,
            };
            let dst = SDL_FRect {
                x: scale,
                y: scale,
                w: w * scale,
                h: h as f32 * scale,
            };
            SDL_RenderTexture(self.renderer, self.fps_texture, &src, &dst);
        }
    }

    /// The menu over the picture's place.
    fn draw_menu(&mut self) {
        let Some(m) = &self.menu else { return };
        let px = m.draw();
        // SAFETY: the renderer is alive; the texture is W × H RGBA, filled with as many pixels.
        unsafe {
            if self.menu_texture.is_null() {
                self.menu_texture = SDL_CreateTexture(
                    self.renderer,
                    SDL_PIXELFORMAT_ABGR8888,
                    SDL_TEXTUREACCESS_STREAMING,
                    crate::menu::W as i32,
                    crate::menu::H as i32,
                );
                if self.menu_texture.is_null() {
                    return;
                }
                SDL_SetTextureScaleMode(self.menu_texture, SDL_SCALEMODE_NEAREST);
                SDL_SetTextureBlendMode(self.menu_texture, SDL_BLENDMODE_BLEND);
            }
            SDL_UpdateTexture(
                self.menu_texture,
                std::ptr::null(),
                px.as_ptr().cast(),
                (crate::menu::W * 4) as i32,
            );
            let dst = self.picture_rect();
            SDL_RenderTexture(self.renderer, self.menu_texture, std::ptr::null(), &dst);
        }
    }

    /// While the menu is open the game waits: the last picture with the menu over it, until it
    /// closes (or the window does).
    fn run_menu(&mut self, tile_frame: Option<&TileFrame>, wide: Option<&Wide>) {
        while self.menu.is_some() && !self.quit {
            self.events();
            let shot = self.shot.as_ref().is_some_and(|(n, _)| *n == self.frames);
            self.measure_next = self.vsync_paced;
            self.render(tile_frame, wide, (0.0, 0.0), 0, shot);
            if shot {
                // The check is taken: on with the game.
                self.shot = None;
                self.menu = None;
            }
            if !self.vsync_paced {
                std::thread::sleep(Duration::from_nanos(FRAME_NANOS));
            }
        }
        self.next = Instant::now();
    }

    /// The Game Boy's buttons the keys hold, and whether fast forward's and rewind's are held.
    fn keyboard(&self) -> (u8, bool, bool) {
        let mut n = 0;
        // SAFETY: SDL_GetKeyboardState returns an array of `n` bools that lives as long as SDL.
        let state = unsafe {
            let p = SDL_GetKeyboardState(&mut n);
            std::slice::from_raw_parts(p, n as usize)
        };
        let held = |i: usize| {
            self.keys[i]
                .iter()
                .any(|sc| state.get(sc.0 as usize).copied().unwrap_or(false))
        };
        const BITS: [u8; 8] = [
            button::UP,
            button::DOWN,
            button::LEFT,
            button::RIGHT,
            button::A,
            button::B,
            button::START,
            button::SELECT,
        ];
        let mut b = 0;
        for (i, bit) in BITS.iter().enumerate() {
            if held(i) {
                b |= bit;
            }
        }
        (b, held(8), held(9))
    }

    /// The buttons the gamepads hold, and whether a right trigger (fast forward) or a left one
    /// (rewind) is pulled.
    fn gamepad(&self) -> (u8, bool, bool) {
        let (a, b) = face_buttons(self.options.settings.gamepad);
        let mut out = 0;
        let mut fast = false;
        let mut rewind = false;
        for &(_, p) in &self.gamepads {
            // SAFETY: `p` is an open gamepad (closed and removed when it goes).
            unsafe {
                let on = |x: SDL_GamepadButton| SDL_GetGamepadButton(p, x);
                let axis = |x: SDL_GamepadAxis| i32::from(SDL_GetGamepadAxis(p, x));
                let (x, y) = (axis(SDL_GAMEPAD_AXIS_LEFTX), axis(SDL_GAMEPAD_AXIS_LEFTY));
                const DEAD: i32 = 16000;
                if on(SDL_GAMEPAD_BUTTON_DPAD_UP) || y < -DEAD {
                    out |= button::UP;
                }
                if on(SDL_GAMEPAD_BUTTON_DPAD_DOWN) || y > DEAD {
                    out |= button::DOWN;
                }
                if on(SDL_GAMEPAD_BUTTON_DPAD_LEFT) || x < -DEAD {
                    out |= button::LEFT;
                }
                if on(SDL_GAMEPAD_BUTTON_DPAD_RIGHT) || x > DEAD {
                    out |= button::RIGHT;
                }
                if on(a) {
                    out |= button::A;
                }
                // The left face button works as B too.
                if on(b) || on(SDL_GAMEPAD_BUTTON_WEST) {
                    out |= button::B;
                }
                if on(SDL_GAMEPAD_BUTTON_START) {
                    out |= button::START;
                }
                if on(SDL_GAMEPAD_BUTTON_BACK) {
                    out |= button::SELECT;
                }
                if axis(SDL_GAMEPAD_AXIS_RIGHT_TRIGGER) > DEAD {
                    fast = true;
                }
                if axis(SDL_GAMEPAD_AXIS_LEFT_TRIGGER) > DEAD {
                    rewind = true;
                }
            }
        }
        (out, fast, rewind)
    }

    /// The rewind button is shown with the on-screen pad, while rewind is on.
    fn rewind_button_shown(&self) -> bool {
        self.touch_shown() && self.options.settings.rewind && self.menu.is_none()
    }

    /// A finger on the rewind button.
    fn touch_rewind(&self) -> bool {
        if !self.rewind_button_shown() {
            return false;
        }
        let (w, h) = self.output_size();
        let r = touch::rewind_button(w, h);
        self.fingers.values().any(|&(x, y)| touch::hits(&r, x, y))
    }

    /// The menu's button is shown with the on-screen pad, while the menu can be opened.
    fn menu_button_shown(&self) -> bool {
        self.touch_shown() && (self.options.settings.menu || self.menu.is_some())
    }

    fn touch_buttons(&self) -> u8 {
        if !self.touch_shown() {
            return 0;
        }
        let (w, h) = self.output_size();
        let controls = touch::layout(w, h);
        self.fingers
            .values()
            .fold(0, |b, &(x, y)| b | touch::press(&controls, x, y))
    }

    /// The on-screen pad over the picture: translucent circles, the pressed ones brighter.
    fn draw_touch(&self, pressed: u8) {
        let (w, h) = self.output_size();
        let mut vertices: Vec<SDL_Vertex> = Vec::new();
        let mut circle = |x: f32, y: f32, r: f32, alpha: f32| {
            const N: usize = 32;
            let color = SDL_FColor {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: alpha,
            };
            let v = |x: f32, y: f32| SDL_Vertex {
                position: SDL_FPoint { x, y },
                color,
                tex_coord: SDL_FPoint { x: 0.0, y: 0.0 },
            };
            for i in 0..N {
                let a0 = i as f32 / N as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / N as f32 * std::f32::consts::TAU;
                vertices.push(v(x, y));
                vertices.push(v(x + r * a0.cos(), y + r * a0.sin()));
                vertices.push(v(x + r * a1.cos(), y + r * a1.sin()));
            }
        };
        if self.menu_button_shown() {
            // A circle with three lines (dots close together), lit while the menu is open.
            let m = touch::menu_button(w, h);
            circle(m.x, m.y, m.r, if self.menu.is_some() { 0.45 } else { 0.22 });
            for row in [-0.3f32, 0.0, 0.3] {
                for k in 0..9 {
                    let dx = (k as f32 / 8.0 - 0.5) * m.r;
                    circle(m.x + dx, m.y + row * m.r, m.r * 0.07, 0.6);
                }
            }
        }
        if self.rewind_button_shown() {
            // A circle with two triangles pointing left, lit while held.
            let r = touch::rewind_button(w, h);
            circle(r.x, r.y, r.r, if self.rewinding { 0.45 } else { 0.22 });
        }
        for c in touch::layout(w, h) {
            let on = pressed & c.buttons != 0;
            circle(c.x, c.y, c.r, if on { 0.45 } else { 0.22 });
            if c.buttons == touch::PAD {
                for (dx, dy, bit) in [
                    (0.0, -0.6, button::UP),
                    (0.0, 0.6, button::DOWN),
                    (-0.6, 0.0, button::LEFT),
                    (0.6, 0.0, button::RIGHT),
                ] {
                    let lit = pressed & bit != 0;
                    circle(
                        c.x + dx * c.r,
                        c.y + dy * c.r,
                        c.r * 0.22,
                        if lit { 0.6 } else { 0.3 },
                    );
                }
            }
        }
        if self.rewind_button_shown() {
            let r = touch::rewind_button(w, h);
            let color = SDL_FColor {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 0.6,
            };
            let v = |x: f32, y: f32| SDL_Vertex {
                position: SDL_FPoint {
                    x: r.x + x * r.r,
                    y: r.y + y * r.r,
                },
                color,
                tex_coord: SDL_FPoint { x: 0.0, y: 0.0 },
            };
            for (tip, back) in touch::REWIND_ARROWS {
                vertices.extend([v(tip, 0.0), v(back, -0.35), v(back, 0.35)]);
            }
        }
        // SAFETY: the vertices are plain data that live through the call.
        unsafe {
            SDL_RenderGeometry(
                self.renderer,
                std::ptr::null_mut(),
                vertices.as_ptr(),
                vertices.len() as i32,
                std::ptr::null(),
                0,
            );
        }
    }

    fn pace(&mut self, fast_forward: bool) {
        if self.vsync_paced && !fast_forward {
            // The present waited for the display.
            self.next = Instant::now();
            return;
        }
        let now = Instant::now();
        self.next += Duration::from_nanos(FRAME_NANOS);
        if fast_forward || self.next < now {
            self.next = now;
        } else {
            std::thread::sleep(self.next - now);
        }
    }
}

impl Host for Window {
    fn audio(&mut self, samples: &[i16]) {
        if self.audio.is_null() || samples.is_empty() {
            return;
        }
        let mixed: Vec<i16>;
        let samples = match &mut self.instruments {
            Some(i) if self.options.settings.instruments() => {
                let mut v = samples.to_vec();
                i.mix(&mut v);
                mixed = v;
                &mixed[..]
            }
            _ => samples,
        };
        let scaled: Vec<i16>;
        let samples = if self.volume < 1.0 {
            scaled = samples
                .iter()
                .map(|&s| (f32::from(s) * self.volume) as i16)
                .collect();
            &scaled[..]
        } else {
            samples
        };
        // SAFETY: the stream is open; SDL copies the samples.
        unsafe {
            let queued = SDL_GetAudioStreamQueued(self.audio);
            // About three frames queued is the aim; far more (the program stalled): start over.
            let bytes_per_frame = (AUDIO_RATE as f32 / 59.7275) * 4.0;
            let target = 3.0 * bytes_per_frame;
            if queued as f32 > 12.0 * bytes_per_frame {
                SDL_ClearAudioStream(self.audio);
            }
            let error = (queued as f32 - target) / target;
            let ratio = 1.0 + (error * 0.01).clamp(-0.01, 0.01);
            SDL_SetAudioStreamFrequencyRatio(self.audio, ratio);
            SDL_PutAudioStreamData(
                self.audio,
                samples.as_ptr().cast(),
                (samples.len() * 2) as i32,
            );
        }
    }

    fn sprite_limit(&self) -> bool {
        self.options.settings.sprite_limit
    }

    fn music_channels(&self) -> u8 {
        match &self.instruments {
            Some(i) if self.options.settings.instruments() => i.translator.map.channels,
            _ => 0,
        }
    }

    fn music_chords(&self) -> bool {
        self.instruments
            .as_ref()
            .is_none_or(|i| i.translator.map.chords)
    }

    fn music(&mut self, events: &[(usize, rc_hw::music::Event)]) {
        if let Some(i) = &mut self.instruments {
            i.notes(events);
        }
    }

    fn english(&self) -> Option<bool> {
        self.options.settings.english()
    }

    fn rewind(&self) -> bool {
        self.options.settings.rewind
    }

    fn hurry(&mut self, on: bool) {
        self.hurry = on;
    }

    fn rumble(&mut self, r: crate::Rumble) {
        if !self.options.settings.rumble || self.fast || self.menu.is_some() {
            return;
        }
        let scale = |x: f32| (x.clamp(0.0, 1.0) * 65535.0) as u16;
        let mut pads = 0;
        for &(_, p) in &self.gamepads {
            // SAFETY: `p` is an open gamepad.
            if unsafe { SDL_RumbleGamepad(p, scale(r.low), scale(r.high), r.ms) } {
                pads += 1;
            }
        }
        if pads > 0 || !self.touch_seen {
            return;
        }
        if !self.vibrator_tried {
            self.vibrator_tried = true;
            self.vibrator = open_vibrator();
        }
        if !self.vibrator.is_null() {
            // SAFETY: the vibrator was opened and its rumble set up in `open_vibrator`.
            unsafe { SDL_PlayHapticRumble(self.vibrator, r.low.max(r.high), r.ms) };
        }
    }

    fn view_margin(&self) -> usize {
        self.margin()
    }

    fn wants_objects(&self) -> bool {
        // The plain picture only: drawn from tiles or blended, the window shows other pixels.
        let set = &self.options.settings;
        self.interpolating() && self.textures.is_none() && !set.frame_blend
    }

    fn view(&self) -> Option<(usize, usize)> {
        let set = &self.options.settings;
        let original = set.view == "original" && set.zoom == 100;
        if original && !set.interpolate {
            return None;
        }
        let (w, h) = self.output_size();
        // With the touch pad shown, no taller view: the pad keeps the room under the picture
        // (a phone held upright).
        let aspect = if self.touch_shown() {
            (w / h).max(SCREEN_W as f32 / SCREEN_H as f32)
        } else {
            w / h
        };
        let (vw, vh) = set.view_size(aspect);
        // A margin to move the view into between frames.
        let m = 2 * self.margin();
        Some((vw + m, vh + m))
    }

    fn frame(
        &mut self,
        picture: &Picture,
        tile_frame: Option<&TileFrame>,
        wide: Option<&Wide>,
    ) -> Input {
        if self.options.settings.frame_blend {
            for ((o, &a), &b) in self
                .blended
                .iter_mut()
                .zip(picture.iter())
                .zip(self.previous.iter())
            {
                *o = ((a & 0x00fe_fefe) >> 1) + ((b & 0x00fe_fefe) >> 1);
            }
            self.previous.copy_from_slice(picture);
        }
        self.count_fps();
        let shown: &Picture = if self.options.settings.frame_blend {
            &self.blended
        } else {
            picture
        };
        // SAFETY: the texture is SCREEN_W × SCREEN_H XRGB8888 and `shown` holds exactly that.
        unsafe {
            SDL_UpdateTexture(
                self.texture,
                std::ptr::null(),
                shown.as_ptr().cast(),
                (SCREEN_W * 4) as i32,
            );
        }
        self.events();
        if let Some((n, w, h)) = self.resize_at {
            if n == self.frames + 1 {
                self.resize_at = None;
                // SAFETY: the window is alive.
                unsafe { SDL_SetWindowSize(self.window, w, h) };
            }
        }
        if self.menu_at == Some(self.frames + 1) {
            self.menu_at = None;
            self.toggle_menu();
        }
        if self.menu.is_some() {
            // The picture this frame would show, with the menu over it, until it closes.
            self.frames += 1;
            if let Some(w) = wide {
                self.upload_wide(w);
            }
            self.run_menu(tile_frame, wide);
            self.frames -= 1;
        }
        let (keys, key_fast, key_rewind) = self.keyboard();
        let (pad, pad_fast, pad_rewind) = self.gamepad();
        let touched = self.touch_buttons();
        let rewind = self.options.settings.rewind
            && (key_rewind || pad_rewind || self.touch_rewind())
            && !self.hurry;
        self.rewinding = rewind;
        // `RC_WINDOW_SHOT`: the frames before the shot's run unpaced (but the last few).
        let to_shot = self
            .shot
            .as_ref()
            .is_some_and(|(n, _)| self.frames + 4 < *n);
        let fast_forward =
            ((key_fast || pad_fast) && self.options.settings.fast_forward) || to_shot || self.hurry;
        // The camera's step since the last frame, when it is one to draw smoothly (small: not a
        // jump to another room).
        let origin = wide.and_then(|w| w.origin);
        let step = if self.interpolating() && !fast_forward {
            rc_hw::wide::camera_step(self.last_origin, origin, self.margin() as i32)
        } else {
            None
        };
        self.last_origin = origin;
        // The view's own step (the camera's, but where the view keeps inside a room's sides).
        let view_origin = wide.and_then(|w| w.view_origin());
        let view_step = if self.interpolating() && !fast_forward {
            rc_hw::wide::camera_step(self.last_view_origin, view_origin, self.margin() as i32)
        } else {
            None
        };
        self.last_view_origin = view_origin;
        // Each object's step on the screen, the same way (the camera's part moves with the view).
        let objects = wide.and_then(|w| w.objects.as_ref());
        let obj_steps = match (
            self.interpolating() && !fast_forward,
            objects,
            self.last_oam,
        ) {
            (true, Some(o), Some(last)) => {
                let s = rc_hw::objects::view_steps(
                    (&last.0, &last.1),
                    (&o.oam, &o.anchors),
                    step,
                    self.margin() as i32,
                );
                s.iter().any(|&d| d != (0, 0)).then_some(s)
            }
            _ => None,
        };
        self.last_oam = objects.map(|o| (o.oam, o.anchors));
        if let Some(w) = wide {
            self.upload_wide(w);
        }
        self.frames += 1;
        let step = match (view_step, obj_steps) {
            (None, Some(_)) => Some((0, 0)),
            (s, _) => s,
        };
        self.moved_shown = false;
        self.moved_offsets = None;
        // Presents that follow each other directly measure the display: vsync's pacing, and the
        // pictures between frames.
        self.measure_next = self.vsync_paced && !fast_forward;
        self.fast = fast_forward;
        if self.frames % 60 == 1 {
            self.ask_frame_rate();
        }
        match step {
            Some(d) if !self.between_frames() => {
                // One picture a frame, half way from the frame before.
                if let (Some(steps), Some(o)) = (&obj_steps, objects) {
                    self.upload_moved(o, steps, 0.5);
                }
                let offset = rc_hw::wide::step_offset(d, 0.5);
                self.render(tile_frame, wide, offset, touched, true);
                self.pace(fast_forward);
            }
            Some(d) => {
                // From where the camera was to where it is, over this frame's time, a picture
                // each refresh (the present waits for it); the objects that moved on the screen
                // each from where it was.
                let start = Instant::now();
                let period = FRAME_NANOS as f32 / 1e9;
                let half_refresh = 0.5 / self.refresh;
                let mut first = true;
                loop {
                    let t = start.elapsed().as_secs_f32() / period;
                    let offset = rc_hw::wide::step_offset(d, t);
                    if let (Some(steps), Some(o)) = (&obj_steps, objects) {
                        self.upload_moved(o, steps, t);
                    }
                    self.measure_next = true;
                    self.render(tile_frame, wide, offset, touched, first);
                    first = false;
                    if start.elapsed().as_secs_f32() + half_refresh >= period {
                        break;
                    }
                }
                self.next = Instant::now();
            }
            None => {
                self.render(tile_frame, wide, (0.0, 0.0), touched, true);
                self.pace(fast_forward);
            }
        }
        let mut buttons =
            keys | pad | touched | crate::null::scripted_buttons(&self.script, self.frames);
        // Opposite directions cancel, as the cartridge never sees both on real hardware.
        for pair in [button::LEFT | button::RIGHT, button::UP | button::DOWN] {
            if buttons & pair == pair {
                buttons &= !pair;
            }
        }
        Input {
            buttons,
            quit: self.quit,
            fast_forward,
            rewind,
            teleport: self.teleport.take().or_else(|| {
                self.script_teleport
                    .filter(|(at, _)| *at == self.frames)
                    .map(|(_, t)| t)
            }),
            edit: self.edit.take(),
        }
    }
}

/// The first haptic device that rumbles (on a phone its vibrator: SDL lists Android's as
/// `VIBRATOR_SERVICE`), or null.
fn open_vibrator() -> *mut SDL_Haptic {
    // SAFETY: SDL calls on the main thread; the list is freed, a device that cannot rumble closed.
    unsafe {
        if !SDL_InitSubSystem(SDL_INIT_HAPTIC) {
            return std::ptr::null_mut();
        }
        let mut n = 0;
        let ids = SDL_GetHaptics(&mut n);
        if ids.is_null() {
            return std::ptr::null_mut();
        }
        let mut found = std::ptr::null_mut();
        for i in 0..usize::try_from(n).unwrap_or(0) {
            let h = SDL_OpenHaptic(*ids.add(i));
            if h.is_null() {
                continue;
            }
            if SDL_InitHapticRumble(h) {
                found = h;
                break;
            }
            SDL_CloseHaptic(h);
        }
        SDL_free(ids.cast());
        found
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the pointers were made in `open` and are destroyed once, in reverse order.
        unsafe {
            for &(_, p) in &self.gamepads {
                SDL_CloseGamepad(p);
            }
            if !self.vibrator.is_null() {
                SDL_CloseHaptic(self.vibrator);
            }
            if !self.audio.is_null() {
                SDL_DestroyAudioStream(self.audio);
            }
            if !self.atlas.is_null() {
                SDL_DestroyTexture(self.atlas);
            }
            SDL_DestroyTexture(self.texture);
            if !self.moved_texture.is_null() {
                SDL_DestroyTexture(self.moved_texture);
            }
            if !self.wide_texture.is_null() {
                SDL_DestroyTexture(self.wide_texture);
            }
            if !self.menu_texture.is_null() {
                SDL_DestroyTexture(self.menu_texture);
            }
            if !self.fps_texture.is_null() {
                SDL_DestroyTexture(self.fps_texture);
            }
            SDL_DestroyRenderer(self.renderer);
            SDL_DestroyWindow(self.window);
            SDL_Quit();
        }
    }
}

/// The gamepad buttons that are the Game Boy's A and B: by position (A the right face button, as
/// on the Game Boy) or by an Xbox pad's labels (A the bottom one). On the Switch SDL's backend
/// reports the Switch's own A (the right button) as the south one and B (the bottom) as the east
/// one, and the pad's labels sit where the Game Boy's are: its A and B either way.
fn face_buttons(layout: PadLayout) -> (SDL_GamepadButton, SDL_GamepadButton) {
    if cfg!(target_os = "horizon") {
        return (SDL_GAMEPAD_BUTTON_SOUTH, SDL_GAMEPAD_BUTTON_EAST);
    }
    match layout {
        PadLayout::Positional => (SDL_GAMEPAD_BUTTON_EAST, SDL_GAMEPAD_BUTTON_SOUTH),
        PadLayout::Labels => (SDL_GAMEPAD_BUTTON_SOUTH, SDL_GAMEPAD_BUTTON_EAST),
    }
}

/// The smoothed textures kept between runs, in the user directory (docs/DEVELOPMENT.md).
const TILE_CACHE: &str = "tiles.cache";

/// SDL's per-user directory for this program (created if missing).
pub fn user_dir() -> Option<PathBuf> {
    // SAFETY: SDL_GetPrefPath returns a NUL-terminated string to free with SDL_free, or null.
    unsafe {
        let p = SDL_GetPrefPath(c"GameRecomp".as_ptr(), c"WarioLand3Recomp".as_ptr());
        if p.is_null() {
            return None;
        }
        let path = PathBuf::from(CStr::from_ptr(p).to_string_lossy().into_owned());
        SDL_free(p.cast());
        Some(path)
    }
}

/// A file through SDL's I/O: on Android a relative path is an asset of the APK.
pub fn load_file(name: &str) -> Option<Vec<u8>> {
    let c = CString::new(name).ok()?;
    let mut size = 0usize;
    // SAFETY: SDL returns a buffer of `size` bytes to free with SDL_free, or null.
    unsafe {
        let p = SDL_LoadFile(c.as_ptr(), &mut size);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p.cast::<u8>(), size).to_vec();
        SDL_free(p);
        Some(v)
    }
}
