// SPDX-License-Identifier: MIT
//! `WarioLand3Recomp.cfg` in the user directory: `key = value` lines, `#` comments. Written with
//! the defaults and their explanations when missing; unknown keys are kept as they are ignored.

use std::path::Path;

/// The settings file's name.
pub const FILE: &str = "WarioLand3Recomp.cfg";

/// How a gamepad's face buttons map to the Game Boy's A and B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadLayout {
    /// By position, as on the Game Boy: A is the right button, B the bottom one.
    Positional,
    /// By the letters an Xbox pad prints: A is the bottom button, B the right one.
    Labels,
}

/// Whether the on-screen pad is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    /// When a finger touches the screen.
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub scale: u32,
    pub fullscreen: bool,
    pub integer_scale: bool,
    pub vsync: bool,
    /// `raw` or `lcd`.
    pub colors: String,
    pub frame_blend: bool,
    /// The hardware's ten objects a line: more on a line vanish for the frame (Wario or an enemy
    /// see-through for a moment). Off draws them all; the game runs the same.
    pub sprite_limit: bool,
    /// `game` (as the save has it, chosen on the title), `english` or `japanese`: the game's
    /// language, set by the game module each frame (and so kept in the save when it is written).
    /// Or a translation ([`LANGUAGES`]: `german`, ...): the game in English, its messages drawn
    /// over in the translation (`crate::captions`).
    pub language: String,
    /// 0..=100.
    pub volume: u32,
    /// `original` (the chip) or `instruments` (the default): the music played again by a
    /// SoundFont's instruments (docs/PLAN.md M6d): the player's in `music/`, else the game's
    /// built-in one.
    pub music: String,
    pub gamepad: PadLayout,
    pub touch: Touch,
    /// `off`, `plain` or `smooth`: draw the picture from its tiles (docs/PLAN.md).
    pub tiles: String,
    /// A texture pack: a folder under `packs/` in the user directory, or empty.
    pub pack: String,
    /// The game's text from the outline font that comes with the program (M PLUS Rounded 1c),
    /// not its pixel font.
    pub font: bool,
    /// Write every new tile to `dump/` in the user directory (to make packs).
    pub dump_tiles: bool,
    /// `original`, `16:9`, `21:9` or `window`: the view's shape; wider than the original shows
    /// more of the level around the picture (docs/PLAN.md M6c); `window` follows the window as
    /// it is resized, also taller than the original (not with the touch pad shown).
    pub view: String,
    /// 100, 75 or 50: the view's scale against the original's; less shows more around it.
    pub zoom: u32,
    /// On displays faster than 60 Hz (with vsync), pictures between two frames: the camera's
    /// motion through a level drawn smoothly, one frame behind.
    pub interpolate: bool,
    /// With a wider view, the game's objects (enemies, items) made as far beyond the screen as
    /// the view reaches (up to 100 pixels), so they are alive where they are seen: a change to
    /// the game, which makes them 24 pixels beyond the screen.
    /// Fast forward (the key below, a gamepad's right trigger): not the original's.
    pub fast_forward: bool,
    /// The settings menu over the game (F1, or Back and Start on a gamepad).
    pub menu: bool,
    /// The game's frames a second in the window's top left corner.
    pub show_fps: bool,
    /// The settings menu's developer page shows its tools (going into a level).
    pub developer: bool,
    /// SDL key names for up, down, left, right, A, B, Start, Select, fast forward.
    pub keys: [String; 9],
}

pub const KEY_NAMES: [&str; 9] = [
    "key_up",
    "key_down",
    "key_left",
    "key_right",
    "key_a",
    "key_b",
    "key_start",
    "key_select",
    "key_fast_forward",
];

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            scale: 4,
            fullscreen: false,
            integer_scale: false,
            vsync: true,
            colors: "raw".into(),
            frame_blend: false,
            sprite_limit: false,
            language: "game".into(),
            volume: 100,
            music: "instruments".into(),
            gamepad: PadLayout::Positional,
            touch: Touch::Auto,
            tiles: "smooth".into(),
            pack: String::new(),
            font: true,
            dump_tiles: false,
            view: "window".into(),
            zoom: 100,
            interpolate: true,
            fast_forward: true,
            menu: true,
            show_fps: false,
            developer: false,
            keys: [
                "Up",
                "Down",
                "Left",
                "Right",
                "X",
                "Z",
                "Return",
                "Backspace",
                "Tab",
            ]
            .map(String::from),
        }
    }
}

const TEMPLATE: &str = "\
# Wario Land 3, recompiled: settings. One `key = value` a line; delete the file for the defaults.

# The window's size as a multiple of 160x144, and full screen (Alt+Enter or F11 switch).
scale = {scale}
fullscreen = {fullscreen}
# Whole multiples only: the sharpest pixels, black bars around them.
integer_scale = {integer_scale}
# Pace by the display when it runs near 60 Hz (smoothest); else by the clock.
vsync = {vsync}
# raw: the colours as the game stores them; lcd: closer to the Color Game Boy's screen.
colors = {colors}
# Blend each picture with the one before (effects that flicker look as on the screen of old).
frame_blend = {frame_blend}
# The hardware's ten objects a line (more vanish for a moment, as on the Game Boy); false shows them all.
sprite_limit = {sprite_limit}
# The game's language: game (as the save has it, chosen on the title screen), english, japanese;
# or a translation drawn over the English game's text (german, spanish, italian, french), from
# lang/<de|es|it|fr>.txt beside this file (none come with the program). Turns on tiles (plain).
language = {language}
# 0 to 100.
volume = {volume}
# original: the Color Game Boy's sound; instruments: the music played by a SoundFont's instruments
# (the built-in one, GeneralUser GS's instruments the music needs; or a .sf2 file of yours in
# music/ beside this file; music/instruments.toml to choose them), the effects and voices still
# the chip's.
music = {music}
# positional: A is the right button, B the bottom one (as on the Game Boy);
# labels: A and B as an Xbox pad prints them.
gamepad = {gamepad}
# The on-screen pad: auto (when the screen is touched), on, off.
touch = {touch}
# Draw the picture from its tiles as textures: off; plain; smooth (enlarged by OmniScale to the
# size they are shown at, sharp on any screen). With a pack (a folder in packs/ beside this file) its pictures replace tiles, and its
# font.ttf with glyphs.txt draws the text. dump_tiles writes every new tile to dump/ for packs.
tiles = {tiles}
pack = {pack}
# The game's text from the outline font that comes with the program (M PLUS Rounded 1c) instead of
# its pixel font; a pack's font.ttf takes its place. Turns on tiles (plain) if they are off.
font = {font}
dump_tiles = {dump_tiles}
# The view: original; 16:9; 21:9; window (the window's shape). Wider shows more of the level around
# the picture, which stays as it is in the middle; the title and menus continue their own background
# where it fits, else bars.
view = {view}
# 100; 75; 50: the view's scale, less shows more around the picture in every direction.
zoom = {zoom}
# On a display faster than 60 Hz (vsync on): the scrolling through levels drawn smoothly between
# the game's frames, one frame later; the game itself runs as ever.
interpolate = {interpolate}
# Fast forward while its key (key_fast_forward) or a gamepad's right trigger is held.
fast_forward = {fast_forward}
# The settings menu over the game: F1, or Back and Start together on a gamepad.
menu = {menu}
# The game's frames a second in the window's top left corner.
show_fps = {show_fps}
# The developer page of the menu (F1, DEVELOPER): its tools shown (going into any level).
developer = {developer}
# Keys, by SDL's names (Up, Return, Left Shift, A, ...).
key_up = {key_up}
key_down = {key_down}
key_left = {key_left}
key_right = {key_right}
key_a = {key_a}
key_b = {key_b}
key_start = {key_start}
key_select = {key_select}
key_fast_forward = {key_fast_forward}
";

/// Stores `v` in `slot` when there is one; says whether there was.
fn set<T>(slot: &mut T, v: Option<T>) -> bool {
    match v {
        Some(v) => {
            *slot = v;
            true
        }
        None => false,
    }
}

impl Settings {
    /// Reads `text`; unknown keys and bad values are reported and skipped.
    pub fn parse(text: &str) -> (Settings, Vec<String>) {
        let mut s = Settings::default();
        let mut warnings = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                warnings.push(format!("line {}: no `=`", n + 1));
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            let flag = |v: &str| match v {
                "true" | "on" | "1" | "yes" => Some(true),
                "false" | "off" | "0" | "no" => Some(false),
                _ => None,
            };
            let ok = match k {
                "scale" => set(
                    &mut s.scale,
                    v.parse().ok().filter(|x| (1..=16).contains(x)),
                ),
                "fullscreen" => set(&mut s.fullscreen, flag(v)),
                "integer_scale" => set(&mut s.integer_scale, flag(v)),
                "vsync" => set(&mut s.vsync, flag(v)),
                "colors" => set(
                    &mut s.colors,
                    ["raw", "lcd"].contains(&v).then(|| v.to_string()),
                ),
                "frame_blend" => set(&mut s.frame_blend, flag(v)),
                "sprite_limit" => set(&mut s.sprite_limit, flag(v)),
                "language" => set(
                    &mut s.language,
                    (matches!(v, "game" | "english" | "japanese")
                        || LANGUAGES.iter().any(|l| l.0 == v))
                    .then(|| v.to_string()),
                ),
                "volume" => set(&mut s.volume, v.parse().ok().filter(|&x| x <= 100)),
                "music" => set(
                    &mut s.music,
                    matches!(v, "original" | "instruments").then(|| v.to_string()),
                ),
                "gamepad" => set(
                    &mut s.gamepad,
                    match v {
                        "positional" => Some(PadLayout::Positional),
                        "labels" => Some(PadLayout::Labels),
                        _ => None,
                    },
                ),
                "touch" => set(
                    &mut s.touch,
                    match v {
                        "auto" => Some(Touch::Auto),
                        "on" => Some(Touch::On),
                        "off" => Some(Touch::Off),
                        _ => None,
                    },
                ),
                "tiles" => set(
                    &mut s.tiles,
                    ["off", "plain", "smooth"]
                        .contains(&v)
                        .then(|| v.to_string()),
                ),
                "pack" => set(&mut s.pack, Some(v.to_string())),
                "font" => set(&mut s.font, flag(v)),
                "dump_tiles" => set(&mut s.dump_tiles, flag(v)),
                "view" => set(
                    &mut s.view,
                    ["original", "16:9", "21:9", "window"]
                        .contains(&v)
                        .then(|| v.to_string()),
                ),
                "interpolate" => set(&mut s.interpolate, flag(v)),
                // A setting of old: part of the wider view now (`WIDE_OBJECTS`).
                "wide_objects" => true,
                "fast_forward" => set(&mut s.fast_forward, flag(v)),
                "menu" => set(&mut s.menu, flag(v)),
                "show_fps" => set(&mut s.show_fps, flag(v)),
                "developer" => set(&mut s.developer, flag(v)),
                "zoom" => set(
                    &mut s.zoom,
                    v.parse().ok().filter(|z| [100, 75, 50].contains(z)),
                ),
                _ => match KEY_NAMES.iter().position(|&x| x == k) {
                    Some(i) => set(&mut s.keys[i], (!v.is_empty()).then(|| v.to_string())),
                    None => false,
                },
            };
            if !ok {
                warnings.push(format!("line {}: `{k} = {v}` not understood", n + 1));
            }
        }
        (s, warnings)
    }

    /// The settings as the file writes them, with the explanations.
    pub fn to_text(&self) -> String {
        let b = |x: bool| if x { "true" } else { "false" };
        let mut t = TEMPLATE
            .replace("{scale}", &self.scale.to_string())
            .replace("{fullscreen}", b(self.fullscreen))
            .replace("{integer_scale}", b(self.integer_scale))
            .replace("{vsync}", b(self.vsync))
            .replace("{colors}", &self.colors)
            .replace("{tiles}", &self.tiles)
            .replace("{pack}", &self.pack)
            .replace("{font}", b(self.font))
            .replace("{dump_tiles}", b(self.dump_tiles))
            .replace("{view}", &self.view)
            .replace("{zoom}", &self.zoom.to_string())
            .replace("{interpolate}", b(self.interpolate))
            .replace("{fast_forward}", b(self.fast_forward))
            .replace("{show_fps}", b(self.show_fps))
            .replace("{developer}", b(self.developer))
            .replace("{menu}", b(self.menu))
            .replace("{frame_blend}", b(self.frame_blend))
            .replace("{sprite_limit}", b(self.sprite_limit))
            .replace("{language}", &self.language)
            .replace("{volume}", &self.volume.to_string())
            .replace("{music}", &self.music)
            .replace(
                "{gamepad}",
                match self.gamepad {
                    PadLayout::Positional => "positional",
                    PadLayout::Labels => "labels",
                },
            )
            .replace(
                "{touch}",
                match self.touch {
                    Touch::Auto => "auto",
                    Touch::On => "on",
                    Touch::Off => "off",
                },
            );
        for (i, name) in KEY_NAMES.iter().enumerate() {
            t = t.replace(&format!("{{{name}}}"), &self.keys[i]);
        }
        t
    }

    /// The file in `dir`, written with the defaults when missing.
    pub fn load(dir: &Path) -> Settings {
        let path = dir.join(FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let (s, warnings) = Settings::parse(&text);
                for w in warnings {
                    eprintln!("{}: {w}", path.display());
                }
                s
            }
            Err(_) => {
                let s = Settings::default();
                let _ = std::fs::create_dir_all(dir);
                let _ = std::fs::write(&path, s.to_text());
                s
            }
        }
    }
}

impl Settings {
    /// The view's size for a window of `window_aspect` (width / height): the original's, or
    /// wider and taller as `view` and `zoom` ask.
    pub fn view_size(&self, window_aspect: f32) -> (usize, usize) {
        let aspect = match self.view.as_str() {
            "16:9" => 16.0 / 9.0,
            "21:9" => 21.0 / 9.0,
            "window" => window_aspect,
            _ => SCREEN_ASPECT,
        };
        rc_hw::wide::Wide::size_for(aspect, self.zoom as f32 / 100.0)
    }
}

/// The original picture's width / height.
const SCREEN_ASPECT: f32 = 160.0 / 144.0;

/// The translations the `language` setting offers: its value, the language's code (the
/// captions'), its name in itself (in the menu's letters).
pub const LANGUAGES: [(&str, &str, &str); 4] = [
    ("german", "de", "DEUTSCH"),
    ("spanish", "es", "ESPANOL"),
    ("italian", "it", "ITALIANO"),
    ("french", "fr", "FRANCAIS"),
];

impl Settings {
    /// Whether the music is to be played by instruments.
    pub fn instruments(&self) -> bool {
        self.music == "instruments"
    }

    /// The language the settings ask for: none as the game has it, else whether English (a
    /// translation runs the game in English).
    pub fn english(&self) -> Option<bool> {
        match self.language.as_str() {
            "english" => Some(true),
            "japanese" => Some(false),
            _ if self.translation().is_some() => Some(true),
            _ => None,
        }
    }

    /// The translation the settings ask for: its code (`de`, ...), none for the game's own text.
    pub fn translation(&self) -> Option<&'static str> {
        LANGUAGES.iter().find(|l| l.0 == self.language).map(|l| l.1)
    }

    /// How tiles are drawn: as `tiles` says, but at least plain when an outline font is set (the
    /// text is drawn from tiles).
    pub fn tile_mode(&self) -> crate::tiles::Mode {
        match self.tiles.as_str() {
            "smooth" => crate::tiles::Mode::Smooth,
            "plain" => crate::tiles::Mode::Plain,
            _ if self.font || self.translation().is_some() => crate::tiles::Mode::Plain,
            _ => crate::tiles::Mode::Off,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_font_turns_tiles_on() {
        let (s, w) = Settings::parse("font = on\ntiles = off\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(s.tile_mode(), crate::tiles::Mode::Plain);
        assert!(s.to_text().contains("font = true"));
        let (s, _) = Settings::parse("font = on\ntiles = smooth\n");
        assert_eq!(s.tile_mode(), crate::tiles::Mode::Smooth);
        let (s, _) = Settings::parse("font = off\ntiles = off\n");
        assert_eq!(s.tile_mode(), crate::tiles::Mode::Off);
        assert_eq!(Settings::default().tile_mode(), crate::tiles::Mode::Smooth);
    }

    #[test]
    fn a_translation_runs_the_game_in_english_on_tiles() {
        let (s, w) = Settings::parse("language = german\nfont = off\ntiles = off\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(s.translation(), Some("de"));
        assert_eq!(s.english(), Some(true));
        assert_eq!(s.tile_mode(), crate::tiles::Mode::Plain);
        assert!(s.to_text().contains("language = german"));
        let (s, w) = Settings::parse("language = klingon\n");
        assert_eq!((s.translation(), w.len()), (None, 1));
    }

    #[test]
    fn an_old_file_with_wide_objects_reads_without_a_warning() {
        // A setting of old, part of the wider view now: read, ignored, not written again.
        let (s, warnings) = Settings::parse("view = 16:9\nwide_objects = false\n");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(s.view, "16:9");
        assert!(!s.to_text().contains("wide_objects"));
    }

    #[test]
    fn defaults_round_trip() {
        let d = Settings::default();
        let (s, w) = Settings::parse(&d.to_text());
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(s.to_text(), d.to_text());
    }

    #[test]
    fn values_and_mistakes() {
        let (s, w) = Settings::parse("scale = 6\ncolors = lcd # note\ngamepad = labels\nkey_a = Space\nnope = 1\nvolume = 400");
        assert_eq!(s.scale, 6);
        assert_eq!(s.colors, "lcd");
        assert_eq!(s.gamepad, PadLayout::Labels);
        assert_eq!(s.keys[4], "Space");
        assert_eq!(w.len(), 2);
    }
}
