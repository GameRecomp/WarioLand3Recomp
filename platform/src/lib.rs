// SPDX-License-Identifier: MIT
//! The host, behind a small API that names no SDL type (docs/ARCHITECTURE.md, "Platform").
//!
//! The runtime calls [`Host::frame`] once per emulated frame, from inside the guest's VBlank: it
//! hands over the picture, gets the buttons back and is paced there. So the guest runs on the
//! program's main thread with no hand-over between threads: SDL wants its window and events
//! there, and a Game Boy frame costs far less than a display refresh.
//!
//! Backends: [`sdl`] (the window, natively on every system) and [`null`] (no window: scripted
//! runs, tests, benchmarks). In the browser there is no SDL: `web/player.js` is the host there
//! (docs/PLAN.md, decision log).

#[cfg(all(feature = "sdl", not(target_family = "wasm")))]
pub mod sdl;

#[cfg(target_os = "horizon")]
pub mod horizon;

pub mod atlas;
pub mod background;
pub mod menu;
pub mod music;
pub mod null;
pub mod omniscale;
pub mod png;
pub mod settings;
pub mod sf2;
pub mod text;
pub mod tiles;
pub mod touch;

pub use settings::Settings;

/// The screen in pixels.
pub const SCREEN_W: usize = 160;
pub const SCREEN_H: usize = 144;

/// One picture: `SCREEN_W × SCREEN_H` pixels as `0x00RRGGBB`.
pub type Picture = [u32; SCREEN_W * SCREEN_H];

/// The Game Boy's buttons, in the bit order of the joypad register's two halves.
pub mod button {
    pub const RIGHT: u8 = 1 << 0;
    pub const LEFT: u8 = 1 << 1;
    pub const UP: u8 = 1 << 2;
    pub const DOWN: u8 = 1 << 3;
    pub const A: u8 = 1 << 4;
    pub const B: u8 = 1 << 5;
    pub const SELECT: u8 = 1 << 6;
    pub const START: u8 = 1 << 7;
}

/// What the host reports after a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Input {
    /// Held buttons ([`button`]).
    pub buttons: u8,
    /// The player closed the window (or the scripted run is over).
    pub quit: bool,
    /// Held: run as fast as possible (no pacing, sound skipped).
    pub fast_forward: bool,
    /// Held: the game goes back, a frame each frame (when [`Host::rewind`] is on).
    pub rewind: bool,
    /// The developer menu asked to go into a level (the game module does it).
    pub teleport: Option<Teleport>,
    /// The developer menu asked to change the game's progress (the game module does it).
    pub edit: Option<DevEdit>,
}

/// A change to the game's progress from the developer menu, made at once and kept in the save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DevEdit {
    /// The coins (0–999).
    Coins(u16),
    /// Everything found and done: a whole game's progress.
    Complete,
}

/// Into a level (1–25, the game's order) at a time of day, or to the mini-golf
/// ([`TELEPORT_GOLF`]), from the developer menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Teleport {
    pub level: u8,
    pub night: bool,
}

/// [`Teleport::level`] for the mini-golf's choice of courses rather than a level.
pub const TELEPORT_GOLF: u8 = 26;

/// [`Teleport::level`] of the first boss ([`BOSSES`]), the others after it.
pub const TELEPORT_BOSS: u8 = 27;

/// The bosses the developer menu goes to: the level (1–25), the room whose door leads to the
/// fight (the level's 256-pixel sector, row × 10 + column, docs/RESEARCH.md "Rooms and doors"),
/// entered through that door as the game does, and where Wario is put then.
pub const BOSSES: [(u8, u8, Arrival); 10] = [
    (1, 6, Arrival::Lift),
    (4, 16, Arrival::At(0x0100, 0x0930)),
    (6, 13, Arrival::At(0x0100, 0x0560)),
    (7, 15, Arrival::Door),
    (8, 26, Arrival::Lift),
    (9, 9, Arrival::At(0x00d0, 0x0678)),
    (10, 27, Arrival::Door),
    (13, 4, Arrival::Door),
    (19, 14, Arrival::Door),
    (19, 23, Arrival::Lift),
];

/// [`Teleport::level`] for the last fight (the clown, the game's own stage 0xC8 from the map).
pub const TELEPORT_FINAL: u8 = TELEPORT_BOSS + BOSSES.len() as u8;

/// Where Wario is once through a boss's door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrival {
    /// Where the door puts him.
    Door,
    /// Out of the pipe the door puts him in (the game's own way out of it is a rise the door
    /// steps leave out): 48 pixels higher, falling onto it.
    Lift,
    /// At this world place (y, x) in the fight's part of the room.
    At(u16, u16),
}

/// What a [`Teleport`] goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A level from its start.
    Level(u8),
    /// The mini-golf's choice of courses.
    Golf,
    /// A level's room (a boss's): the level, the room, where Wario is put.
    Room(u8, u8, Arrival),
    /// The last fight.
    Final,
}

impl Teleport {
    pub fn target(self) -> Target {
        match self.level {
            TELEPORT_GOLF => Target::Golf,
            l if l >= TELEPORT_FINAL => Target::Final,
            l if l >= TELEPORT_BOSS => {
                let (level, room, at) = BOSSES[usize::from(l - TELEPORT_BOSS)];
                Target::Room(level, room, at)
            }
            l => Target::Level(l),
        }
    }
}

/// How the program starts.
#[derive(Debug, Clone)]
pub struct Options {
    pub title: String,
    pub settings: Settings,
    /// The texture pack's folder, when one is set and exists.
    pub pack_dir: Option<std::path::PathBuf>,
    /// Where `dump_tiles` writes.
    pub dump_dir: Option<std::path::PathBuf>,
    /// Where the settings file is (the menu saves to it).
    pub settings_dir: Option<std::path::PathBuf>,
    /// The levels' names as the game shows them (1–25; read from the cartridge by the game
    /// module, empty where unknown), for the developer menu.
    pub level_names: Vec<String>,
    /// The game's instrument map for `music = instruments` (`assets/music/<game>.toml`, built
    /// into the game module; empty: the defaults by timbre).
    pub music_map: &'static str,
    /// The game's built-in SoundFont for `music = instruments` when the player has none (the
    /// map's instruments cut out of a General MIDI bank, `sf2-subset`); empty: none.
    pub soundfont: &'static [u8],
}

impl Default for Options {
    fn default() -> Options {
        Options {
            title: "Wario Land 3".into(),
            settings: Settings::default(),
            pack_dir: None,
            dump_dir: None,
            settings_dir: None,
            level_names: Vec::new(),
            music_map: "",
            soundfont: &[],
        }
    }
}

/// A host the runtime drives.
pub trait Host {
    /// A finished picture (and its tile layer, when the PPU records one; and the wider view
    /// around it, when [`Host::view`] asked for one and the game provides surroundings): show it,
    /// pace to the Game Boy's ~59.73 frames a second and return the input as it is now.
    fn frame(
        &mut self,
        picture: &Picture,
        tiles: Option<&rc_hw::tiles::TileFrame>,
        wide: Option<&rc_hw::wide::Wide>,
    ) -> Input;

    /// The size of the view to show, when it is larger than the picture (docs/PLAN.md M6c).
    fn view(&self) -> Option<(usize, usize)> {
        None
    }

    /// The part of [`Host::view`]'s width and height each side kept for moving the view between
    /// frames (not shown at rest).
    fn view_margin(&self) -> usize {
        0
    }

    /// Whether the wider view should carry the frame's objects and the background under them
    /// (the window moves each object between frames).
    fn wants_objects(&self) -> bool {
        false
    }

    /// Whether the game's objects should be made as far beyond the screen as the wider view
    /// reaches: part of the wider view, [`WIDE_OBJECTS`] (only tests ask otherwise).
    fn wide_objects(&self) -> bool {
        WIDE_OBJECTS
    }

    /// Whether the PPU keeps to the hardware's ten objects a line (the original), else draws
    /// them all (`sprite_limit`).
    fn sprite_limit(&self) -> bool {
        true
    }

    /// The game's language as the settings ask (`language`): none as the game has it, else
    /// whether English; the game module applies it (the runtime's `Surroundings::language`).
    fn english(&self) -> Option<bool> {
        None
    }

    /// Stereo samples (interleaved, 48 kHz) the APU produced since the last call.
    fn audio(&mut self, _samples: &[i16]) {}

    /// The sound channels whose music instruments play (bit 0: channel 1; `music =
    /// instruments` with a SoundFont); 0, the original: the chip plays everything.
    fn music_channels(&self) -> u8 {
        0
    }

    /// Whether arpeggios read from the music are held as chords (the instrument map's
    /// `chords`).
    fn music_chords(&self) -> bool {
        true
    }

    /// The music's notes for the samples [`Host::audio`] gets next, each at its stereo frame
    /// among them (all at 0 when none follow: fast forward). Only while [`Host::music_channels`]
    /// asks for some.
    fn music(&mut self, _events: &[(usize, rc_hw::music::Event)]) {}

    /// While on, the game drives itself (the developer menu's way into a level): run unpaced, as
    /// fast forward does.
    fn hurry(&mut self, _on: bool) {}

    /// Something in the game hit hard (the game module says what): rumble, when the setting is
    /// on and there is something to rumble with.
    fn rumble(&mut self, _rumble: Rumble) {}

    /// Whether the machine keeps its states to go back to (the setting `rewind`): while on,
    /// [`Input::rewind`] goes back.
    fn rewind(&self) -> bool {
        false
    }
}

/// A rumble: the strength of the low (heavy) and the high (light) motor, 0 to 1, for `ms`
/// milliseconds. A phone's single vibrator takes the stronger of the two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rumble {
    pub low: f32,
    pub high: f32,
    pub ms: u32,
}

impl Rumble {
    /// The strongest of both: two rumbles in one frame become one.
    pub fn max(self, o: Rumble) -> Rumble {
        Rumble {
            low: self.low.max(o.low),
            high: self.high.max(o.high),
            ms: self.ms.max(o.ms),
        }
    }
}

/// The window when it can be opened, else the null backend.
pub fn open(options: &Options, headless: bool) -> Result<Box<dyn Host>, String> {
    #[cfg(all(feature = "sdl", not(target_family = "wasm")))]
    if !headless {
        return Ok(Box::new(sdl::Window::open(options)?));
    }
    let _ = (options, headless);
    Ok(Box::new(null::Null::new(options)))
}

/// Whether a wider view (docs/PLAN.md M6c) has the game make enemies and items as far beyond the
/// screen as the view reaches, so they are alive where they are seen (the game makes them 24
/// pixels beyond the screen). A change to the game, but part of the wider view: not a setting,
/// fixed here (the maintainer's call).
pub const WIDE_OBJECTS: bool = true;

/// The sample rate of [`Host::audio`].
pub const AUDIO_RATE: u32 = 48_000;

/// Where the program keeps saves and settings: `$RC_USER_DIR`, else the system's per-user
/// directory for applications (SDL's preference path; on the Switch
/// `sdmc:/switch/WarioLand3Recomp`), else `user/` here.
pub fn user_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("RC_USER_DIR") {
        return d.into();
    }
    #[cfg(target_os = "horizon")]
    {
        horizon::user_dir()
    }
    #[cfg(not(target_os = "horizon"))]
    {
        #[cfg(all(feature = "sdl", not(target_family = "wasm")))]
        if let Some(d) = sdl::user_dir() {
            return d;
        }
        std::path::PathBuf::from("user")
    }
}

/// Time between two Game Boy frames: 70224 dots at 4 194 304 Hz.
pub const FRAME_NANOS: u64 = 70224 * 1_000_000_000 / 4_194_304;
