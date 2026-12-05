// SPDX-License-Identifier: MIT
//! The settings menu drawn over the game (F1, or Back and Start on a gamepad): the settings of
//! `WarioLand3Recomp.cfg` with their values, changed with the d-pad and saved to the file. No SDL
//! here: the window feeds it buttons and shows the picture it draws.
//!
//! The letters are a 5 × 7 pixel font of our own, capitals, digits and a few signs.

use crate::settings::{PadLayout, Settings, Touch};

/// The menu's picture: the Game Boy's size, so it scales with the game's picture.
pub const W: usize = 160;
pub const H: usize = 144;

/// What a change asks of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Nothing beyond the new value (the window reads it every frame).
    Live,
    /// The window's size or full screen: the window applies it.
    Window,
    /// Takes effect at the next start (the renderer, the PPU's colours or tile layer).
    Restart,
}

/// Lines in sight at once, from row `FIRST_Y` on, 8 rows each.
pub const SHOWN: usize = 16;
const FIRST_Y: usize = 9;

/// A line of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Scale,
    Fullscreen,
    IntegerScale,
    Vsync,
    Colors,
    FrameBlend,
    SpriteLimit,
    Language,
    Volume,
    Music,
    Gamepad,
    Touch,
    Rumble,
    Tiles,
    Font,
    Pack,
    View,
    Zoom,
    Interpolate,
    FastForward,
    Rewind,
    ShowFps,
    /// The developer page ([`Menu::lines`]).
    Developer,
    Save,
    Close,
    /// The developer page's lines: its tools on or off, the level to go into, the time of day
    /// there, going, back to the settings.
    DevOn,
    DevLevel,
    DevTime,
    DevCoins,
    DevComplete,
    DevStart,
    DevBack,
}

/// The levels by the map's names, in the game's order (1–25).
pub const LEVEL_NAMES: [&str; 25] = [
    "N1", "N2", "N3", "N4", "N5", "N6", "W1", "W2", "W3", "W4", "W5", "W6", "S1", "S2", "S3", "S4",
    "S5", "S6", "E1", "E2", "E3", "E4", "E5", "E6", "E7",
];

pub const ITEMS: [Item; 25] = [
    Item::Scale,
    Item::Fullscreen,
    Item::IntegerScale,
    Item::Vsync,
    Item::Colors,
    Item::FrameBlend,
    Item::SpriteLimit,
    Item::Language,
    Item::Volume,
    Item::Music,
    Item::Gamepad,
    Item::Touch,
    Item::Rumble,
    Item::Tiles,
    Item::Font,
    Item::Pack,
    Item::View,
    Item::Zoom,
    Item::Interpolate,
    Item::FastForward,
    Item::Rewind,
    Item::ShowFps,
    Item::Developer,
    Item::Save,
    Item::Close,
];

/// A press the menu reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
}

/// What the window does after a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Changed(Effect),
    /// Close, after saving the settings when asked.
    Close {
        save: bool,
    },
    /// Close and go into a level (the developer page).
    Teleport(crate::Teleport),
    /// A change to the game's progress (the menu stays open).
    Edit(crate::DevEdit),
}

/// The menu's state: the line chosen, the settings as changed so far.
#[derive(Debug, Clone)]
pub struct Menu {
    /// Its lines: [`ITEMS`] in the window, fewer where some do not apply (the browser).
    pub items: &'static [Item],
    pub at: usize,
    /// The first line shown: the menu scrolls when it has more lines than fit.
    pub top: usize,
    /// The packs to choose from (folders in `packs/`, or the browser's).
    pub packs: Vec<String>,
    pub settings: Settings,
    /// A change waits for the next start.
    pub restart: bool,
    /// The developer page is open, the settings' line it was opened from; the level chosen
    /// there (none yet) and the time of day.
    pub developer: bool,
    main_at: usize,
    pub dev_level: Option<u8>,
    pub dev_night: bool,
    /// The coins SET COINS gives.
    pub dev_coins: u16,
    /// The levels' names (1–25, from the cartridge; empty where unknown), shown after the codes.
    pub level_names: Vec<String>,
    /// A SoundFont was found for `music = instruments` (else the line says there is none).
    pub soundfont: bool,
}

fn cycle<T: PartialEq + Copy>(list: &[T], now: T, step: i32) -> T {
    let i = list.iter().position(|&x| x == now).unwrap_or(0) as i32;
    list[(i + step).rem_euclid(list.len() as i32) as usize]
}

fn cycle_str(list: &[&str], now: &str, step: i32) -> String {
    let i = list.iter().position(|&x| x == now).unwrap_or(0) as i32;
    list[(i + step).rem_euclid(list.len() as i32) as usize].to_string()
}

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Scale => "WINDOW SIZE",
            Item::Fullscreen => "FULL SCREEN",
            Item::IntegerScale => "WHOLE PIXELS",
            Item::Vsync => "VSYNC",
            Item::Colors => "COLOURS",
            Item::FrameBlend => "FRAME BLEND",
            Item::SpriteLimit => "SPRITE LIMIT",
            Item::Language => "LANGUAGE",
            Item::Volume => "VOLUME",
            Item::Music => "MUSIC",
            Item::Gamepad => "PAD A/B",
            Item::Touch => "TOUCH PAD",
            Item::Rumble => "RUMBLE",
            Item::Tiles => "TILES",
            Item::Font => "ROUND FONT",
            Item::Pack => "PACK",
            Item::View => "VIEW",
            Item::Zoom => "ZOOM",
            Item::Interpolate => "SMOOTH SCROLL",
            Item::FastForward => "FAST FORWARD",
            Item::Rewind => "REWIND",
            Item::ShowFps => "SHOW FPS",
            Item::Developer => "DEVELOPER",
            Item::Save => "SAVE AND CLOSE",
            Item::Close => "CLOSE",
            Item::DevOn => "ENABLED",
            Item::DevLevel => "GO TO",
            Item::DevCoins => "SET COINS",
            Item::DevComplete => "100% SAVE",
            Item::DevTime => "TIME OF DAY",
            Item::DevStart => "START",
            Item::DevBack => "BACK",
        }
    }

    /// The value as shown.
    pub fn value(self, s: &Settings) -> String {
        let b = |v: bool| if v { "ON" } else { "OFF" }.to_string();
        match self {
            Item::Scale => format!("{}X", s.scale),
            Item::Fullscreen => b(s.fullscreen),
            Item::IntegerScale => b(s.integer_scale),
            Item::Vsync => b(s.vsync),
            Item::Colors => s.colors.to_uppercase(),
            Item::FrameBlend => b(s.frame_blend),
            Item::SpriteLimit => b(s.sprite_limit),
            Item::Language => s.language.to_uppercase(),
            Item::Volume => format!("{}%", s.volume),
            Item::Music => s.music.to_uppercase(),
            Item::Gamepad => match s.gamepad {
                PadLayout::Positional => "POSITION".into(),
                PadLayout::Labels => "LABELS".into(),
            },
            Item::Touch => match s.touch {
                Touch::Auto => "AUTO".into(),
                Touch::On => "ON".into(),
                Touch::Off => "OFF".into(),
            },
            Item::Tiles => s.tiles.to_uppercase(),
            Item::Font => b(s.font),
            Item::Pack if s.pack.is_empty() => "NONE".into(),
            Item::Pack => s.pack.to_uppercase(),
            Item::View => s.view.to_uppercase(),
            Item::Zoom => format!("{}%", s.zoom),
            Item::Interpolate => b(s.interpolate),
            Item::FastForward => b(s.fast_forward),
            Item::Rewind => b(s.rewind),
            Item::ShowFps => b(s.show_fps),
            Item::Rumble => b(s.rumble),
            Item::Developer => ">".into(),
            Item::DevOn => b(s.developer),
            // The page's own state: [`Menu::draw`].
            Item::DevLevel
            | Item::DevTime
            | Item::DevStart
            | Item::DevCoins
            | Item::DevComplete
            | Item::DevBack
            | Item::Save
            | Item::Close => String::new(),
        }
    }

    /// Changes the value one step (`step` ±1); what it asks of the window.
    pub fn change(self, s: &mut Settings, step: i32) -> Option<Effect> {
        Some(match self {
            Item::Scale => {
                s.scale = (s.scale as i32 + step).clamp(1, 8) as u32;
                Effect::Window
            }
            Item::Fullscreen => {
                s.fullscreen = !s.fullscreen;
                Effect::Window
            }
            Item::IntegerScale => {
                s.integer_scale = !s.integer_scale;
                Effect::Live
            }
            Item::Vsync => {
                s.vsync = !s.vsync;
                Effect::Restart
            }
            Item::Colors => {
                s.colors = cycle_str(&["raw", "lcd"], &s.colors, step);
                Effect::Restart
            }
            Item::FrameBlend => {
                s.frame_blend = !s.frame_blend;
                Effect::Live
            }
            Item::SpriteLimit => {
                s.sprite_limit = !s.sprite_limit;
                Effect::Live
            }
            Item::Language => {
                s.language = cycle_str(&["game", "english", "japanese"], &s.language, step);
                Effect::Live
            }
            Item::Volume => {
                s.volume = (s.volume as i32 + 10 * step).clamp(0, 100) as u32;
                Effect::Live
            }
            Item::Music => {
                s.music = cycle_str(&["original", "instruments"], &s.music, step);
                Effect::Live
            }
            Item::Gamepad => {
                s.gamepad = cycle(&[PadLayout::Positional, PadLayout::Labels], s.gamepad, step);
                Effect::Live
            }
            Item::Touch => {
                s.touch = cycle(&[Touch::Auto, Touch::On, Touch::Off], s.touch, step);
                Effect::Live
            }
            Item::Rumble => {
                s.rumble = !s.rumble;
                Effect::Live
            }
            Item::Tiles => {
                s.tiles = cycle_str(&["off", "plain", "smooth"], &s.tiles, step);
                Effect::Restart
            }
            Item::Font => {
                s.font = !s.font;
                Effect::Restart
            }
            Item::View => {
                s.view = cycle_str(&["original", "16:9", "21:9", "window"], &s.view, step);
                Effect::Live
            }
            Item::Zoom => {
                s.zoom = cycle(&[100, 75, 50], s.zoom, step);
                Effect::Live
            }
            Item::Interpolate => {
                s.interpolate = !s.interpolate;
                Effect::Live
            }
            Item::FastForward => {
                s.fast_forward = !s.fast_forward;
                Effect::Live
            }
            Item::Rewind => {
                s.rewind = !s.rewind;
                Effect::Live
            }
            Item::ShowFps => {
                s.show_fps = !s.show_fps;
                Effect::Live
            }
            Item::DevOn => {
                s.developer = !s.developer;
                Effect::Live
            }
            // The packs there are, the developer page: [`Menu::press`].
            Item::Pack
            | Item::Developer
            | Item::DevLevel
            | Item::DevTime
            | Item::DevStart
            | Item::DevCoins
            | Item::DevComplete
            | Item::DevBack
            | Item::Save
            | Item::Close => return None,
        })
    }
}

impl Menu {
    pub fn new(settings: Settings) -> Menu {
        Menu::with_items(settings, &ITEMS)
    }

    /// A menu of these lines only.
    pub fn with_items(settings: Settings, items: &'static [Item]) -> Menu {
        Menu {
            items,
            at: 0,
            top: 0,
            packs: Vec::new(),
            settings,
            restart: false,
            developer: false,
            main_at: 0,
            dev_level: None,
            dev_night: false,
            dev_coins: 999,
            level_names: Vec::new(),
            soundfont: true,
        }
    }

    /// The lines shown: the settings, or the developer page's (its tools while on, the time of
    /// day and going once a level is chosen).
    pub fn lines(&self) -> Vec<Item> {
        if !self.developer {
            return self.items.to_vec();
        }
        let mut l = vec![Item::DevOn];
        if self.settings.developer {
            l.push(Item::DevLevel);
            match self.dev_level {
                Some(l2) if l2 >= crate::TELEPORT_GOLF => l.push(Item::DevStart),
                Some(_) => l.extend([Item::DevTime, Item::DevStart]),
                None => {}
            }
            l.extend([Item::DevCoins, Item::DevComplete]);
        }
        l.push(Item::DevBack);
        l
    }

    /// A line's value as shown.
    fn shown_value(&self, item: Item) -> String {
        match item {
            Item::DevLevel => match self.dev_level {
                Some(crate::TELEPORT_GOLF) => "MINI-GOLF".into(),
                Some(crate::TELEPORT_FINAL) => "LAST BOSS".into(),
                Some(l) if l >= crate::TELEPORT_BOSS => {
                    let n = l - crate::TELEPORT_BOSS;
                    let (level, _, _) = crate::BOSSES[usize::from(n)];
                    format!("BOSS {} {}", n + 1, LEVEL_NAMES[usize::from(level) - 1])
                }
                Some(l) => {
                    let code = LEVEL_NAMES[usize::from(l) - 1];
                    match self.level_names.get(usize::from(l) - 1) {
                        // The menu's font has a plain apostrophe only.
                        Some(n) if !n.is_empty() => format!("{code} {}", n.replace('’', "'")),
                        _ => code.into(),
                    }
                }
                None => "CHOOSE".into(),
            },
            Item::DevTime => if self.dev_night { "NIGHT" } else { "DAY" }.into(),
            Item::DevCoins => format!("< {} >", self.dev_coins),
            Item::DevComplete => "SET".into(),
            Item::Music if self.settings.instruments() && !self.soundfont => "NO SOUNDFONT".into(),
            _ => item.value(&self.settings),
        }
    }

    /// A press on the developer page.
    fn press_developer(&mut self, p: Press) -> Outcome {
        let lines = self.lines();
        let item = lines[self.at.min(lines.len() - 1)];
        let step = match p {
            Press::Left => -1,
            Press::Right | Press::Confirm => 1,
            _ => 0,
        };
        let back = |m: &mut Menu| {
            m.developer = false;
            m.at = m.main_at;
            m.top = m.first_line();
            Outcome::Stay
        };
        match (p, item) {
            (Press::Back, _) | (Press::Confirm, Item::DevBack) => return back(self),
            (Press::Up, _) => self.at = (self.at + lines.len() - 1) % lines.len(),
            (Press::Down, _) => self.at = (self.at + 1) % lines.len(),
            (_, Item::DevOn) if step != 0 => {
                self.settings.developer = !self.settings.developer;
                return Outcome::Changed(Effect::Live);
            }
            (_, Item::DevLevel) if step != 0 => {
                // The levels, the mini-golf, the bosses, the last one.
                let n = i32::from(crate::TELEPORT_FINAL);
                let now = self
                    .dev_level
                    .map_or(if step > 0 { 0 } else { 1 }, i32::from);
                self.dev_level = Some(((now - 1 + step).rem_euclid(n) + 1) as u8);
            }
            (_, Item::DevTime) if step != 0 => self.dev_night = !self.dev_night,
            (Press::Confirm, Item::DevCoins) => {
                return Outcome::Edit(crate::DevEdit::Coins(self.dev_coins));
            }
            (Press::Left | Press::Right, Item::DevCoins) => {
                // Steps of 100, the ends in between.
                let to = i32::from(self.dev_coins) + 100 * step;
                self.dev_coins = match to {
                    t if t > 999 && self.dev_coins < 999 => 999,
                    t if t > 999 => 0,
                    t if t < 0 && self.dev_coins > 0 => 0,
                    t if t < 0 => 999,
                    t => t as u16,
                };
            }
            (Press::Confirm, Item::DevComplete) => {
                return Outcome::Edit(crate::DevEdit::Complete);
            }
            (Press::Confirm, Item::DevStart) => {
                if let Some(level) = self.dev_level {
                    return Outcome::Teleport(crate::Teleport {
                        level,
                        night: self.dev_night,
                    });
                }
            }
            _ => {}
        }
        self.top = self.first_line();
        Outcome::Stay
    }

    pub fn press(&mut self, p: Press) -> Outcome {
        if self.developer {
            return self.press_developer(p);
        }
        let item = self.items[self.at];
        if item == Item::Developer && matches!(p, Press::Right | Press::Confirm) {
            self.developer = true;
            self.main_at = self.at;
            self.at = 0;
            self.top = 0;
            return Outcome::Stay;
        }
        if item == Item::Pack {
            let step = match p {
                Press::Left => -1,
                Press::Right | Press::Confirm => 1,
                _ => 0,
            };
            if step != 0 {
                // None, then each pack there is.
                let mut names: Vec<&str> = vec![""];
                names.extend(self.packs.iter().map(String::as_str));
                self.settings.pack = cycle_str(&names, &self.settings.pack, step);
                self.restart = true;
                return Outcome::Changed(Effect::Restart);
            }
        }
        let changed = |m: &mut Menu, step: i32| match item.change(&mut m.settings, step) {
            Some(e) => {
                m.restart |= e == Effect::Restart;
                Outcome::Changed(e)
            }
            None => Outcome::Stay,
        };
        match p {
            Press::Up => {
                self.at = (self.at + self.items.len() - 1) % self.items.len();
                self.top = self.first_line();
                Outcome::Stay
            }
            Press::Down => {
                self.at = (self.at + 1) % self.items.len();
                self.top = self.first_line();
                Outcome::Stay
            }
            Press::Left => changed(self, -1),
            Press::Right => changed(self, 1),
            Press::Confirm => match item {
                Item::Save => Outcome::Close { save: true },
                Item::Close => Outcome::Close { save: false },
                _ => changed(self, 1),
            },
            Press::Back => Outcome::Close { save: false },
        }
    }

    /// The first line to show: `top`, moved as little as keeps the chosen line in sight.
    pub fn first_line(&self) -> usize {
        let most = self.lines().len().saturating_sub(SHOWN);
        self.top
            .min(self.at)
            .max((self.at + 1).saturating_sub(SHOWN))
            .min(most)
    }

    /// The menu as RGBA pixels (`W` × `H`): a dark panel, the lines in sight, the chosen one
    /// marked, and a scroll bar at the right edge when not all fit.
    pub fn draw(&self) -> Vec<[u8; 4]> {
        let mut px = vec![[0, 0, 0, 0]; W * H];
        for p in px.iter_mut() {
            *p = [16, 16, 32, 216];
        }
        let white = [240, 240, 240, 255];
        let grey = [150, 150, 170, 255];
        let gold = [255, 210, 60, 255];
        let title = if self.developer {
            "DEVELOPER"
        } else {
            "SETTINGS"
        };
        text(&mut px, 4, 1, title, gold);
        let top = self.first_line();
        let lines = self.lines();
        for (i, item) in lines.iter().enumerate().skip(top).take(SHOWN) {
            let y = FIRST_Y + (i - top) * 8;
            let chosen = i == self.at;
            if chosen {
                for yy in y.saturating_sub(1)..(y + 8).min(H) {
                    for xx in 1..W - 1 {
                        px[yy * W + xx] = [60, 60, 110, 240];
                    }
                }
                text(&mut px, 2, y, ">", gold);
            }
            let colour = if chosen { white } else { grey };
            text(&mut px, 8, y, item.label(), colour);
            let v = fit(&self.shown_value(*item), item.label());
            let x = W.saturating_sub(4 + 6 * v.chars().count());
            text(&mut px, x, y, &v, colour);
        }
        if lines.len() > SHOWN {
            // The bar's track along the lines, its thumb the part in sight.
            let (y0, h) = (FIRST_Y - 1, SHOWN * 8);
            let thumb = h * SHOWN / lines.len();
            let at = y0 + (h - thumb) * top / (lines.len() - SHOWN);
            for y in y0..y0 + h {
                let c = if (at..at + thumb).contains(&y) {
                    grey
                } else {
                    [40, 40, 70, 240]
                };
                for x in W - 2..W {
                    px[y * W + x] = c;
                }
            }
        }
        if self.restart {
            // Over the title's line, right of it.
            text(&mut px, W - 4 - 6 * 13, 1, "*: NEXT START", gold);
        }
        px
    }
}

/// Writes `s` at (`x`, `y`): 6 pixels a letter.
pub fn text(px: &mut [[u8; 4]], x: usize, y: usize, s: &str, colour: [u8; 4]) {
    text_in(px, W, x, y, s, colour);
}

/// [`text`] into pixels `width` wide.
pub fn text_in(px: &mut [[u8; 4]], width: usize, x: usize, y: usize, s: &str, colour: [u8; 4]) {
    let height = px.len() / width;
    for (i, ch) in s.chars().enumerate() {
        let rows = glyph(ch);
        for (r, bits) in rows.iter().enumerate() {
            for c in 0..5 {
                if bits & (0x10 >> c) != 0 {
                    let (xx, yy) = (x + i * 6 + c, y + r);
                    if xx < width && yy < height {
                        px[yy * width + xx] = colour;
                    }
                }
            }
        }
    }
}

/// A value cut to the room right of its label (a level's name: its beginning), ending in a full
/// stop where cut.
fn fit(value: &str, label: &str) -> String {
    // Letters are 6 pixels; the label starts at 8, the value ends 4 before the edge, a letter's
    // room between them.
    let room = (W - 8 - 4 - 6 * (label.chars().count() + 1)) / 6;
    if value.chars().count() <= room {
        return value.to_string();
    }
    let mut cut: String = value.chars().take(room.saturating_sub(1)).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('.');
    cut
}

/// A letter's seven rows, five bits each (bit 4 the left column). Lower case is drawn as capitals;
/// letters the font lacks are blank.
pub fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x0e, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0e],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        ':' => [0x00, 0x0c, 0x0c, 0x00, 0x0c, 0x0c, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0c, 0x0c],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x0c, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1f, 0x00, 0x00, 0x00],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '*' => [0x00, 0x04, 0x15, 0x0e, 0x15, 0x04, 0x00],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '+' => [0x00, 0x04, 0x04, 0x1f, 0x04, 0x04, 0x00],
        '?' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_developer_page_opens_its_tools_and_goes_into_a_level() {
        let mut m = Menu::new(Settings::default());
        m.at = ITEMS.iter().position(|&i| i == Item::Developer).unwrap();
        assert_eq!(m.press(Press::Confirm), Outcome::Stay);
        assert!(m.developer);
        // Off: only the switch and the way back.
        assert_eq!(m.lines(), vec![Item::DevOn, Item::DevBack]);
        assert_eq!(m.press(Press::Confirm), Outcome::Changed(Effect::Live));
        assert!(m.settings.developer);
        // On: the level to choose; once chosen, the time of day and going. The progress's tools
        // below.
        let tools = [Item::DevCoins, Item::DevComplete, Item::DevBack];
        assert_eq!(
            m.lines(),
            [&[Item::DevOn, Item::DevLevel][..], &tools].concat()
        );
        m.press(Press::Down);
        assert_eq!(m.shown_value(Item::DevLevel), "CHOOSE");
        m.press(Press::Left);
        assert_eq!(
            m.shown_value(Item::DevLevel),
            "LAST BOSS",
            "left from none: the last"
        );
        assert_eq!(
            m.lines(),
            [&[Item::DevOn, Item::DevLevel, Item::DevStart][..], &tools].concat()
        );
        m.press(Press::Left);
        assert_eq!(m.shown_value(Item::DevLevel), "BOSS 10 E1");
        for _ in 0..10 {
            m.press(Press::Left);
        }
        assert_eq!(m.shown_value(Item::DevLevel), "MINI-GOLF");
        // The bosses, the last one, then round to the levels.
        for _ in 0..14 {
            m.press(Press::Right);
        }
        assert_eq!(m.shown_value(Item::DevLevel), "N3");
        assert_eq!(
            m.lines(),
            [
                &[Item::DevOn, Item::DevLevel, Item::DevTime, Item::DevStart][..],
                &tools
            ]
            .concat()
        );
        m.press(Press::Down);
        m.press(Press::Right);
        assert_eq!(m.shown_value(Item::DevTime), "NIGHT");
        m.press(Press::Down);
        assert_eq!(
            m.press(Press::Confirm),
            Outcome::Teleport(crate::Teleport {
                level: 3,
                night: true
            })
        );
        // The coins: 999 to start with, steps of 100 with the ends between.
        m.press(Press::Down);
        assert_eq!(m.lines()[m.at], Item::DevCoins);
        assert_eq!(m.shown_value(Item::DevCoins), "< 999 >");
        m.press(Press::Left);
        assert_eq!(m.dev_coins, 899);
        m.press(Press::Right);
        assert_eq!(m.dev_coins, 999);
        m.press(Press::Right);
        assert_eq!(m.dev_coins, 0, "past the end: round");
        assert_eq!(
            m.press(Press::Confirm),
            Outcome::Edit(crate::DevEdit::Coins(0))
        );
        m.press(Press::Down);
        assert_eq!(
            m.press(Press::Confirm),
            Outcome::Edit(crate::DevEdit::Complete)
        );
        // Back to the settings, on the line it was opened from.
        m.press(Press::Back);
        assert!(!m.developer);
        assert_eq!(m.items[m.at], Item::Developer);
        let px = m.draw();
        assert_eq!(px.len(), W * H);
    }

    #[test]
    fn a_level_shows_its_name_cut_to_the_line() {
        let mut m = Menu::new(Settings::default());
        m.level_names = vec!["The Volcano’s Base".into(); 25];
        m.dev_level = Some(8);
        let v = m.shown_value(Item::DevLevel);
        assert_eq!(v, "W2 The Volcano's Base");
        let shown = fit(&v, Item::DevLevel.label());
        assert_eq!(shown, "W2 The Volcano's.");
        assert!(8 + 6 * (Item::DevLevel.label().len() + 1) + 6 * shown.len() + 4 <= W);
        m.level_names.clear();
        assert_eq!(
            m.shown_value(Item::DevLevel),
            "W2",
            "without names: the code"
        );
    }

    #[test]
    fn the_lines_in_sight_fit_and_scroll() {
        // The last line's seven rows of glyph end inside the panel.
        const { assert!(FIRST_Y + (SHOWN - 1) * 8 + 7 <= H) };
        let mut m = Menu::new(Settings::default());
        for _ in 0..SHOWN - 1 {
            m.press(Press::Down);
        }
        assert_eq!(m.top, 0, "the last line in sight");
        m.press(Press::Down);
        assert_eq!(m.top, 1, "one further: scrolled by one");
        m.press(Press::Up);
        assert_eq!(m.top, 1, "back up inside: stays");
        while ITEMS[m.at] != Item::Close {
            m.press(Press::Down);
        }
        assert_eq!(m.top, ITEMS.len() - SHOWN);
        m.press(Press::Down);
        assert_eq!((m.at, m.top), (0, 0), "round to the first");
        m.press(Press::Up);
        assert_eq!(m.top, ITEMS.len() - SHOWN, "and to the last");
        // The chosen line is drawn wherever it is.
        let px = m.draw();
        assert!(px.contains(&[60, 60, 110, 240]));
    }

    #[test]
    fn moving_and_changing() {
        let mut m = Menu::new(Settings {
            view: "original".into(),
            tiles: "off".into(),
            ..Settings::default()
        });
        assert_eq!(m.press(Press::Up), Outcome::Stay);
        assert_eq!(ITEMS[m.at], Item::Close, "wraps to the last line");
        m.at = ITEMS.iter().position(|&i| i == Item::Volume).unwrap();
        assert_eq!(m.press(Press::Left), Outcome::Changed(Effect::Live));
        assert_eq!(m.settings.volume, 90);
        m.at = ITEMS.iter().position(|&i| i == Item::View).unwrap();
        m.press(Press::Right);
        assert_eq!(m.settings.view, "16:9");
        m.press(Press::Left);
        m.press(Press::Left);
        assert_eq!(m.settings.view, "window", "wraps");
        assert!(!m.restart);
        m.at = ITEMS.iter().position(|&i| i == Item::Tiles).unwrap();
        assert_eq!(m.press(Press::Confirm), Outcome::Changed(Effect::Restart));
        assert_eq!(m.settings.tiles, "plain");
        assert!(m.restart);
        m.at = ITEMS.iter().position(|&i| i == Item::Save).unwrap();
        assert_eq!(m.press(Press::Confirm), Outcome::Close { save: true });
        assert_eq!(m.press(Press::Back), Outcome::Close { save: false });
    }

    #[test]
    fn every_value_round_trips_through_the_file() {
        let mut m = Menu::new(Settings::default());
        for (i, item) in ITEMS.iter().enumerate() {
            m.at = i;
            for _ in 0..3 {
                item.change(&mut m.settings, 1);
            }
        }
        let (back, warnings) = Settings::parse(&m.settings.to_text());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(back.to_text(), m.settings.to_text());
    }

    #[test]
    fn every_label_and_value_has_its_letters() {
        let s = Settings::default();
        for item in ITEMS {
            for ch in item.label().chars().chain(item.value(&s).chars()) {
                assert!(ch == ' ' || glyph(ch) != [0; 7], "{ch:?} in {item:?}");
            }
        }
        let px = Menu::new(s).draw();
        assert!(px.contains(&[240, 240, 240, 255]), "text drawn");
    }
}
