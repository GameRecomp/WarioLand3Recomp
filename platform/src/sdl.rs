// SPDX-License-Identifier: MIT
//! The SDL3 window: the picture as a streaming texture scaled by SDL's renderer (whichever GPU
//! API it picks: Vulkan, Direct3D 12, Metal, OpenGL), the keyboard, and pacing to the Game Boy's
//! frame rate, the sound as an audio stream. Gamepads, touch and rate control follow in M6
//! (docs/PLAN.md).

use crate::{button, Host, Input, Options, Picture, AUDIO_RATE, FRAME_NANOS, SCREEN_H, SCREEN_W};
use sdl3_sys::everything::*;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Window {
    window: *mut SDL_Window,
    renderer: *mut SDL_Renderer,
    texture: *mut SDL_Texture,
    /// Null when no audio device could be opened: the game runs silently then.
    audio: *mut SDL_AudioStream,
    fullscreen: bool,
    quit: bool,
    next: Instant,
}

fn error(what: &str) -> String {
    // SAFETY: SDL_GetError returns a valid, NUL-terminated string owned by SDL.
    let msg = unsafe { CStr::from_ptr(SDL_GetError()) };
    format!("{what}: {}", msg.to_string_lossy())
}

impl Window {
    pub fn open(options: &Options) -> Result<Window, String> {
        let title = CString::new(options.title.as_str()).map_err(|e| e.to_string())?;
        let scale = options.scale.max(1) as i32;
        // SAFETY: plain SDL calls in the documented order; every pointer is checked before use
        // and owned by the returned Window, which destroys them in Drop.
        unsafe {
            if !SDL_Init(SDL_INIT_VIDEO | SDL_INIT_GAMEPAD) {
                return Err(error("SDL_Init"));
            }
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
            let mut flags = SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY;
            if options.fullscreen {
                flags |= SDL_WINDOW_FULLSCREEN;
            }
            let window = SDL_CreateWindow(
                title.as_ptr(),
                SCREEN_W as i32 * scale,
                SCREEN_H as i32 * scale,
                flags,
            );
            if window.is_null() {
                return Err(error("SDL_CreateWindow"));
            }
            let renderer = SDL_CreateRenderer(window, std::ptr::null());
            if renderer.is_null() {
                return Err(error("SDL_CreateRenderer"));
            }
            let presentation = if options.integer_scale {
                SDL_LOGICAL_PRESENTATION_INTEGER_SCALE
            } else {
                SDL_LOGICAL_PRESENTATION_LETTERBOX
            };
            SDL_SetRenderLogicalPresentation(
                renderer,
                SCREEN_W as i32,
                SCREEN_H as i32,
                presentation,
            );
            // Pacing is ours (FRAME_NANOS): vsync only keeps the picture from tearing.
            SDL_SetRenderVSync(renderer, i32::from(options.vsync));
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
            Ok(Window {
                window,
                renderer,
                texture,
                audio,
                fullscreen: options.fullscreen,
                quit: false,
                next: Instant::now(),
            })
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
                    if sc == SDL_SCANCODE_F11 || (alt && sc == SDL_SCANCODE_RETURN) {
                        self.fullscreen = !self.fullscreen;
                        SDL_SetWindowFullscreen(self.window, self.fullscreen);
                    } else if sc == SDL_SCANCODE_ESCAPE && self.fullscreen {
                        self.fullscreen = false;
                        SDL_SetWindowFullscreen(self.window, false);
                    }
                }
            }
        }
    }

    fn buttons(&self) -> u8 {
        const KEYS: [(SDL_Scancode, u8); 9] = [
            (SDL_SCANCODE_RIGHT, button::RIGHT),
            (SDL_SCANCODE_LEFT, button::LEFT),
            (SDL_SCANCODE_UP, button::UP),
            (SDL_SCANCODE_DOWN, button::DOWN),
            (SDL_SCANCODE_X, button::A),
            (SDL_SCANCODE_Z, button::B),
            (SDL_SCANCODE_BACKSPACE, button::SELECT),
            (SDL_SCANCODE_RSHIFT, button::SELECT),
            (SDL_SCANCODE_RETURN, button::START),
        ];
        let mut n = 0;
        // SAFETY: SDL_GetKeyboardState returns an array of `n` bools that lives as long as SDL.
        let keys = unsafe {
            let p = SDL_GetKeyboardState(&mut n);
            std::slice::from_raw_parts(p, n as usize)
        };
        let held = |sc: SDL_Scancode| keys.get(sc.0 as usize).copied().unwrap_or(false);
        let mut b = 0;
        for (sc, bit) in KEYS {
            if held(sc) {
                b |= bit;
            }
        }
        // Opposite directions cancel, as the cartridge never sees both on real hardware.
        if b & (button::LEFT | button::RIGHT) == button::LEFT | button::RIGHT {
            b &= !(button::LEFT | button::RIGHT);
        }
        if b & (button::UP | button::DOWN) == button::UP | button::DOWN {
            b &= !(button::UP | button::DOWN);
        }
        b
    }

    fn fast_forward(&self) -> bool {
        let mut n = 0;
        // SAFETY: as in `buttons`.
        let keys = unsafe {
            let p = SDL_GetKeyboardState(&mut n);
            std::slice::from_raw_parts(p, n as usize)
        };
        keys.get(SDL_SCANCODE_TAB.0 as usize)
            .copied()
            .unwrap_or(false)
    }
}

impl Host for Window {
    fn audio(&mut self, samples: &[i16]) {
        if self.audio.is_null() || samples.is_empty() {
            return;
        }
        // SAFETY: the stream is open; SDL copies the samples.
        unsafe {
            // More than a tenth of a second queued (the pacing ran late): drop, rather than lag.
            let limit = (AUDIO_RATE / 10 * 4) as i32;
            if SDL_GetAudioStreamQueued(self.audio) > limit {
                return;
            }
            SDL_PutAudioStreamData(
                self.audio,
                samples.as_ptr().cast(),
                (samples.len() * 2) as i32,
            );
        }
    }

    fn frame(&mut self, picture: &Picture) -> Input {
        // SAFETY: the texture is SCREEN_W × SCREEN_H XRGB8888 and `picture` holds exactly that.
        unsafe {
            SDL_UpdateTexture(
                self.texture,
                std::ptr::null(),
                picture.as_ptr().cast(),
                (SCREEN_W * 4) as i32,
            );
            SDL_SetRenderDrawColor(self.renderer, 0, 0, 0, 255);
            SDL_RenderClear(self.renderer);
            SDL_RenderTexture(
                self.renderer,
                self.texture,
                std::ptr::null(),
                std::ptr::null(),
            );
            SDL_RenderPresent(self.renderer);
        }
        self.events();
        let fast_forward = self.fast_forward();
        // Pace to the Game Boy's frame rate; a late frame does not make the next one come sooner.
        let now = Instant::now();
        self.next += Duration::from_nanos(FRAME_NANOS);
        if fast_forward || self.next < now {
            self.next = now;
        } else {
            std::thread::sleep(self.next - now);
        }
        Input {
            buttons: self.buttons(),
            quit: self.quit,
            fast_forward,
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the pointers were made in `open` and are destroyed once, in reverse order.
        unsafe {
            if !self.audio.is_null() {
                SDL_DestroyAudioStream(self.audio);
            }
            SDL_DestroyTexture(self.texture);
            SDL_DestroyRenderer(self.renderer);
            SDL_DestroyWindow(self.window);
            SDL_Quit();
        }
    }
}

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
