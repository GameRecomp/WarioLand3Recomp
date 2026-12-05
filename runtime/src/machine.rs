// SPDX-License-Identifier: MIT
//! The machine: CPU state, bus and host together, the event service and the interpreter's loop.
//!
//! The CPU state and the rest ([`Ctx`]) are separate allocations: lifted code holds `&mut Cpu`
//! and reaches the rest through [`Cpu::ctx`] when it calls into the runtime, so the two are never
//! borrowed through each other.

use crate::bus::Bus;
use crate::interp;
use crate::trace::{self, Trace};
use rc_abi::Cpu;
use rc_platform::{Host, Input};

/// Where the cartridge RAM is kept between runs.
pub trait Battery {
    /// The cartridge RAM saved last time, if any.
    fn load(&mut self) -> Option<Vec<u8>>;
    /// The cartridge RAM to keep.
    fn save(&mut self, data: &[u8]);
}

/// What lies around the screen, for a wider view (docs/PLAN.md M6c): a game module that knows
/// where its levels are kept gives the screen's place in the world and the world's cells.
pub trait Surroundings {
    /// The world pixel at the screen's top left, when the screen shows a part of the world the
    /// game keeps a map of (else the screen's own background is continued where it fits, and
    /// the rest gets bars).
    fn origin(&mut self, bus: &Bus) -> Option<(i32, i32)>;
    /// The tile number and CGB attributes of world cell (`cx`, `cy`), 8 × 8 pixels each.
    fn cell(&self, bus: &Bus, cx: i32, cy: i32) -> Option<(u8, u8)>;
    /// Whether the screen is one to show as it is, between bars (the game's story scenes, which
    /// look wrong continued): no surroundings, no objects beside it.
    fn original_only(&self, _bus: &Bus) -> bool {
        false
    }
    /// Whether a tile (by its shape: FNV-1a 64 of its 16 bytes, as `TileKey::shape_hash`) is a
    /// screen's frame texture (the map's checks around the picture): where a screen without a
    /// map does not continue, the texture does, instead of bars.
    fn frame_texture(&self, _shape: u64) -> bool {
        false
    }
    /// Whether a tile is a frame texture only where a row has a run of it (eight cells or more:
    /// the best times' checks, whose tile the map's picture also uses, a few at a time).
    fn row_texture(&self, _shape: u64) -> bool {
        false
    }
    /// The game's objects to draw beyond the screen (those OAM cannot place there), front first;
    /// asked after `origin`.
    fn sprites(&self, _bus: &Bus) -> Vec<rc_hw::wide::Sprite> {
        Vec::new()
    }
    /// Between frames, while the game waits for the next (halted), when the host wants the
    /// game's objects made as far as the view reaches: `beyond` the screen in pixels each side
    /// (left and right, above and below). A change to the game's state.
    fn objects_for_view(&mut self, _bus: &mut Bus, _beyond: (usize, usize)) {}
    /// Each frame, when the host's settings ask for a language (true: English): the game's
    /// language set so.
    fn language(&mut self, _bus: &mut Bus, _english: bool) {}
    /// The sound channels an effect holds now (bit 0: channel 1), as the game's sound engine
    /// knows it: their notes stay the chip's when instruments play the music (docs/PLAN.md M6d).
    fn music_held(&self, _bus: &Bus) -> u8 {
        0
    }
    /// The developer menu's change to the game's progress, between frames.
    fn edit(&mut self, _bus: &mut Bus, _edit: rc_platform::DevEdit) {}
    /// The calls into the game to watch for [`Surroundings::rumble`] (`Bus::call_watch`), asked
    /// once.
    fn calls_to_watch(&self) -> Option<crate::bus::CallWatch> {
        None
    }
    /// After each frame: the rumble for what happened in it, from the calls watched then.
    fn rumble(
        &mut self,
        _bus: &Bus,
        _calls: &[crate::bus::WatchedCall],
    ) -> Option<rc_platform::Rumble> {
        None
    }
    /// The world's left and right edges (world pixels, the right exclusive) the view may show
    /// where the screen is now, asked after `origin`: a view wider than the screen keeps inside
    /// them where they are farther apart than it is wide (no bars at a level's side), the screen
    /// then off its middle. None: the screen in the middle always.
    fn sides(&self) -> Option<(i32, i32)> {
        None
    }
    /// The groups of the OAM entries `oam` (the picture's), asked after `origin`: which entries
    /// make one object of the game and where it is in the world (`rc_hw::objects::Anchors`), so
    /// the pictures between two frames move it as one.
    fn anchors(&self, _oam: &[u8; 160]) -> rc_hw::objects::Anchors {
        [None; 40]
    }
}

/// Where the screen lies across a view `width` pixels wide (`margin` of them each side kept
/// for moving the view between frames, never shown at rest): its left edge's x. In the middle,
/// unless the world's `sides` (with the screen's left at world x `screen_x`) leave room for the
/// whole shown part: then the shown part is kept inside them, as near the middle as they allow.
pub fn screen_place(
    width: usize,
    margin: usize,
    screen_x: i32,
    sides: Option<(i32, i32)>,
) -> usize {
    let middle = (width - rc_hw::SCREEN_W) / 2;
    let shown = width.saturating_sub(2 * margin);
    let Some((left, right)) = sides else {
        return middle;
    };
    if shown <= rc_hw::SCREEN_W || right - left < shown as i32 {
        return middle;
    }
    let half = (shown - rc_hw::SCREEN_W) as i32 / 2;
    let shown_left = (screen_x - half).clamp(left, right - shown as i32);
    let at = margin as i32 + screen_x - shown_left;
    // The screen wholly in the shown part, else the middle (a camera outside its room).
    if (margin as i32..=(margin + shown - rc_hw::SCREEN_W) as i32).contains(&at) {
        at as usize
    } else {
        middle
    }
}

/// No saving (tests, benchmarks).
pub struct NoBattery;

impl Battery for NoBattery {
    fn load(&mut self) -> Option<Vec<u8>> {
        None
    }
    fn save(&mut self, _: &[u8]) {}
}

/// Everything but the CPU state.
pub struct Ctx {
    pub bus: Box<Bus>,
    host: Box<dyn Host>,
    battery: Box<dyn Battery>,
    /// Frames shown so far.
    pub frames: u64,
    /// Stop after this frame (`run_*_for`).
    pub frame_limit: u64,
    /// The host asked to stop.
    pub quit: bool,
    /// Stop running: the host asked to, or the frame limit was reached. Lifted code unwinds.
    pub stop: bool,
    input: Input,
    /// Frames since cartridge RAM was last written to the battery.
    since_save: u32,
    /// `RC_TRACE=pc`: how often each (bank, address) began an instruction.
    pub pc_counts: Option<std::collections::HashMap<(u16, u16), u64>>,
    /// `RC_TRACE=code`: what ran, for the discovery.
    pub trace: Option<Box<Trace>>,
    /// `RC_FRAMEHASH`: each frame's picture hash.
    pub frame_hashes: Option<Vec<u64>>,
    /// How often the dispatcher entered lifted or native code.
    pub entries: u64,
    /// `RC_RECORD`: the buttons of every frame, to replay a session (`RC_INPUT`).
    pub inputs: Option<Vec<u8>>,
    /// Instructions the dispatcher had to interpret (no lifted code there), by (bank, address).
    pub misses: std::collections::BTreeMap<(u16, u16), u64>,
    /// The game's surroundings for a wider view, and the view last drawn.
    pub surroundings: Option<Box<dyn Surroundings>>,
    wide: Option<rc_hw::wide::Wide>,
    /// The frame each side of a screen continued from its own background last fitted (left,
    /// right): a side keeps continuing a few frames after ([`FIT_HOLD`]).
    fill_fit: [u64; 2],
    /// The frame texture's cells a screen without a map last showed: a screen that scrolls on
    /// (the best times' list) may write over the map's rows that held it, while its tile still
    /// has the texture's shape.
    fill_texture: Vec<TextureCell>,
    /// The developer menu asked to go into a level: the run stops for the game module to do it.
    pub teleport: Option<rc_platform::Teleport>,
    /// Buttons held instead of the host's (the game module driving the game).
    pub buttons_override: Option<u8>,
    /// The game module drives the game unpaced ([`Ctx::hurry`]): no rumble.
    hurrying: bool,
    /// The APU's dot when the music's notes were last handed over (docs/PLAN.md M6d).
    music_from: u64,
    /// `RC_MUSIC_LOG=raw`: the APU's register writes on stderr, each frame (the tap on).
    pub apu_log: bool,
    /// The states to go back to, while the host's `rewind` is on (crate::rewind).
    history: Option<Box<crate::rewind::History>>,
    /// Going back: the frames shown are run again from earlier states, silent.
    rewinding: bool,
    /// A state waits to be put back once the run stopped ([`rewound`]).
    restore: bool,
    /// The cartridge RAM as the going back began (saved again after it, when it changed).
    sram_before_rewind: Vec<u8>,
}

/// FNV-1a over a picture's pixels: frames compared between runs (lifted and interpreted).
pub fn picture_hash(picture: &[u32]) -> u64 {
    picture.iter().fold(0xcbf2_9ce4_8422_2325, |h, &p| {
        (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3)
    })
}

pub struct Machine {
    pub cpu: Box<Cpu>,
    /// Owned; also reachable as `cpu.ctx`. Freed in `Drop`.
    ctx: *mut Ctx,
}

impl Drop for Machine {
    fn drop(&mut self) {
        // SAFETY: `ctx` came from `Box::into_raw` in `new` and is freed once, here.
        unsafe { drop(Box::from_raw(self.ctx)) };
    }
}

impl std::ops::Deref for Machine {
    type Target = Ctx;
    fn deref(&self) -> &Ctx {
        // SAFETY: `ctx` is valid for the machine's life; no lifted code runs during this borrow.
        unsafe { &*self.ctx }
    }
}

impl std::ops::DerefMut for Machine {
    fn deref_mut(&mut self) -> &mut Ctx {
        // SAFETY: as in `deref`.
        unsafe { &mut *self.ctx }
    }
}

impl Machine {
    /// A Color Game Boy with `rom` inserted, as the boot ROM leaves it.
    pub fn new(
        rom: &[u8],
        ram_size: usize,
        host: Box<dyn Host>,
        mut battery: Box<dyn Battery>,
    ) -> Machine {
        let mut bus = Box::new(Bus::new(rom, ram_size));
        if let Some(saved) = battery.load() {
            bus.load_sram(&saved);
        }
        let mut cpu = Box::new(Cpu::after_boot_cgb());
        crate::native::bind(&mut cpu);
        bus.map(&mut cpu);
        bus.set_deadline(&mut cpu);
        let ctx = Box::into_raw(Box::new(Ctx {
            bus,
            host,
            battery,
            frames: 0,
            frame_limit: u64::MAX,
            quit: false,
            stop: false,
            input: Input::default(),
            since_save: 0,
            pc_counts: None,
            trace: None,
            frame_hashes: None,
            misses: Default::default(),
            surroundings: None,
            wide: None,
            fill_fit: [0; 2],
            fill_texture: Vec::new(),
            inputs: None,
            entries: 0,
            teleport: None,
            buttons_override: None,
            hurrying: false,
            music_from: 0,
            apu_log: false,
            history: None,
            rewinding: false,
            restore: false,
            sram_before_rewind: Vec::new(),
        }));
        cpu.ctx = ctx.cast();
        Machine { cpu, ctx }
    }

    /// The console switched off and on again with `sram` as its cartridge RAM (the developer
    /// menu's way into a level): a new bus and CPU as after the boot ROM; the host, the battery,
    /// the surroundings and the count of frames stay. The PPU's colours and tile layer are the
    /// caller's to set again.
    pub fn reset(&mut self, sram: &[u8]) {
        let rom = self.bus.rom().to_vec();
        let ram_size = self.bus.sram().len();
        let mut bus = Box::new(Bus::new(&rom, ram_size));
        bus.load_sram(sram);
        let ctx = self.ctx;
        *self.cpu = Cpu::after_boot_cgb();
        crate::native::bind(&mut self.cpu);
        bus.map(&mut self.cpu);
        bus.set_deadline(&mut self.cpu);
        self.cpu.ctx = ctx.cast();
        let x = &mut **self;
        // The calls watched go on being watched.
        bus.call_watch = x.bus.call_watch.take().map(|mut w| {
            w.seen.clear();
            w
        });
        x.bus = bus;
        x.wide = None;
        // Another console: nothing to go back to.
        x.history = None;
        x.rewinding = false;
        x.restore = false;
        x.stop = false;
        x.since_save = 0;
        x.input = Input::default();
        // A new APU: what the instruments played ends.
        x.music_from = 0;
        let off: Vec<_> = (0..4)
            .map(|ch| (0, rc_hw::music::Event::Off { ch }))
            .collect();
        x.host.music(&off);
    }

    /// Both halves at once.
    pub fn parts(&mut self) -> (&mut Cpu, &mut Ctx) {
        // SAFETY: the CPU state and the context are separate allocations.
        (&mut self.cpu, unsafe { &mut *self.ctx })
    }

    /// Interprets until the host asks to stop.
    pub fn run_interpreted(&mut self) {
        self.run_interpreted_for(u64::MAX);
    }

    /// Interprets until `frames` more frames were shown (or the host asks to stop).
    pub fn run_interpreted_for(&mut self, frames: u64) {
        let (c, x) = self.parts();
        x.stop = x.quit;
        x.frame_limit = x.frames.saturating_add(frames);
        loop {
            if c.cycles >= c.deadline {
                let pc = c.pc;
                let entered = service(c, x);
                if entered {
                    if let Some(t) = &mut x.trace {
                        t.interrupt(c.pc, pc, c.sp);
                    }
                }
                if x.stop {
                    if rewound(c, x) {
                        continue;
                    }
                    break;
                }
            }
            if let Some(t) = &mut x.trace {
                let pc = c.pc;
                let from = trace::loc(c, &x.bus, pc);
                let op = x.bus.peek(pc);
                let len = u16::from(rc_sm83::decode(pc, &[op, 0, 0]).len);
                let k = trace::kind(op);
                let halted = x.bus.halted;
                let sp = c.sp;
                interp::step(c, &mut x.bus);
                if !halted {
                    t.before(from);
                    t.after(c, &x.bus, from, k, len, sp);
                }
                continue;
            }
            if let Some(counts) = &mut x.pc_counts {
                let pc = c.pc;
                let bank = if (0x4000..0x8000).contains(&pc) {
                    c.rom_bank
                } else {
                    0
                };
                *counts.entry((bank, pc)).or_default() += 1;
            } else if interp::skip_countdown(c, &x.bus) {
                continue;
            }
            interp::step(c, &mut x.bus);
        }
    }

    /// The most executed (bank, address) pairs, most first.
    pub fn hottest(&self, n: usize) -> Vec<((u16, u16), u64)> {
        let mut v: Vec<_> = self
            .pc_counts
            .iter()
            .flatten()
            .map(|(&k, &c)| (k, c))
            .collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
}

/// Recorded buttons as `RC_INPUT` text: `frame:buttons:frames` for every run of held buttons.
pub fn input_script(inputs: &[u8]) -> String {
    const NAMES: [(u8, char); 8] = [
        (rc_platform::button::UP, 'u'),
        (rc_platform::button::DOWN, 'd'),
        (rc_platform::button::LEFT, 'l'),
        (rc_platform::button::RIGHT, 'r'),
        (rc_platform::button::A, 'a'),
        (rc_platform::button::B, 'b'),
        (rc_platform::button::SELECT, 's'),
        (rc_platform::button::START, 't'),
    ];
    let mut out = Vec::new();
    let mut i = 0;
    while i < inputs.len() {
        let b = inputs[i];
        let start = i;
        while i < inputs.len() && inputs[i] == b {
            i += 1;
        }
        if b != 0 {
            let names: String = NAMES
                .iter()
                .filter(|(m, _)| b & m != 0)
                .map(|&(_, c)| c)
                .collect();
            // Frames count from 1; the buttons returned with frame n are held from frame n on.
            out.push(format!("{}:{names}:{}", start + 1, i - start));
        }
    }
    out.join(",")
}

impl Ctx {
    fn frame(&mut self, c: &Cpu) {
        self.frames += 1;
        self.bus.catch_up_audio(c);
        let samples: Vec<i16> = self.bus.apu.take_samples().collect();
        if self.apu_log {
            for w in self.bus.apu.take_writes() {
                let s = w.dot as f64 / rc_hw::music::DOTS_PER_SECOND as f64;
                eprintln!("apu   {s:9.4} s {:04x} {:02x}", w.addr, w.value);
            }
        }
        self.music(&samples);
        if !self.input.fast_forward && !self.rewinding {
            self.host.audio(&samples);
        }
        if let Some(h) = &mut self.frame_hashes {
            h.push(picture_hash(&self.bus.ppu.picture[..]));
        }
        let t0 = self.bus.profile.as_ref().map(|_| std::time::Instant::now());
        self.objects_for_view();
        self.bus.ppu.all_objects = !self.host.sprite_limit();
        if let (Some(english), Some(s)) = (self.host.english(), self.surroundings.as_mut()) {
            s.language(&mut self.bus, english);
        }
        self.rumble();
        let wide = self.draw_wide();
        self.input = self.host.frame(
            &self.bus.ppu.picture,
            self.bus.ppu.tiles.as_deref(),
            if wide { self.wide.as_ref() } else { None },
        );
        if let (Some(p), Some(t0)) = (&mut self.bus.profile, t0) {
            p.host += t0.elapsed();
        }
        if let Some(t) = self.input.teleport.take() {
            self.teleport = Some(t);
            self.stop = true;
        }
        if let (Some(e), Some(s)) = (self.input.edit.take(), self.surroundings.as_mut()) {
            s.edit(&mut self.bus, e);
        }
        if let Some(b) = self.buttons_override {
            self.input.buttons = b;
        }
        if let Some(v) = &mut self.inputs {
            v.push(self.input.buttons);
        }
        self.bus.set_buttons(self.input.buttons);
        self.bus
            .apu
            .set_output(!self.input.fast_forward && !self.input.rewind);
        self.bus.apu.set_music(self.host.music_channels());
        let chords = self.host.music_chords();
        if let Some(m) = self.bus.apu.music_mut() {
            m.set_chords(chords);
        }
        if self.input.quit {
            self.quit = true;
        }
        if self.quit || self.frames >= self.frame_limit {
            self.stop = true;
        }
        self.rewind(c);
        // Save when the game closes cartridge RAM after writing it, or a second after the last
        // write if it never does, and when the program stops (not while going back).
        self.since_save += 1;
        if self.bus.sram_dirty
            && (self.bus.save_due || self.since_save > 60 || self.quit)
            && (!self.rewinding || self.quit)
        {
            self.save();
        }
    }

    /// The end of a frame for rewinding (crate::rewind): the state kept, or, while the host's
    /// [`Input::rewind`] is held, the one before the frame shown put back once the run stopped
    /// ([`rewound`]), to run the frame before it again.
    fn rewind(&mut self, c: &Cpu) {
        if !self.host.rewind() || self.hurrying {
            self.history = None;
            self.rewinding = false;
            return;
        }
        let h = self.history.get_or_insert_with(Default::default);
        if self.input.rewind && !self.quit && self.teleport.is_none() && h.back() {
            if !self.rewinding {
                self.rewinding = true;
                self.sram_before_rewind = self.bus.sram().to_vec();
                // What the instruments played ends (the notes run backwards are not played).
                let off: Vec<_> = (0..4)
                    .map(|ch| (0, rc_hw::music::Event::Off { ch }))
                    .collect();
                self.host.music(&off);
            }
            self.restore = true;
            self.stop = true;
            return;
        }
        if self.rewinding {
            self.rewinding = false;
            // Back before a save: the game's progress is what it was then.
            if self.bus.sram() != self.sram_before_rewind.as_slice() {
                self.bus.sram_dirty = true;
            }
            self.sram_before_rewind = Vec::new();
        }
        h.push(c, &self.bus);
    }

    /// The music's notes since the last frame to the host, each at its place among `samples`
    /// (all at the start when there are none: fast forward); the channels an effect holds, as the
    /// game module knows them, stay the chip's.
    fn music(&mut self, samples: &[i16]) {
        let (from, to) = (self.music_from, self.bus.apu.now());
        self.music_from = to;
        if self.bus.apu.music_mut().is_none() {
            return;
        }
        if let Some(held) = self.surroundings.as_ref().map(|s| s.music_held(&self.bus)) {
            if let Some(m) = self.bus.apu.music_mut() {
                m.set_held(held, to);
            }
        }
        let notes = self.bus.apu.take_notes();
        if notes.is_empty() || self.rewinding {
            return;
        }
        let frames = (samples.len() / 2) as u64;
        let span = to.saturating_sub(from).max(1);
        let placed: Vec<(usize, rc_hw::music::Event)> = notes
            .iter()
            .map(|t| {
                let at = t.dot.saturating_sub(from).min(span) * frames / span;
                (at.min(frames.saturating_sub(1)) as usize, t.event)
            })
            .collect();
        self.host.music(&placed);
    }

    /// The game module's rumble for the frame (not while it drives the game into a level; the
    /// host leaves it out while fast forward is held).
    fn rumble(&mut self) {
        let Some(s) = self.surroundings.as_mut() else {
            return;
        };
        if self.bus.call_watch.is_none() {
            self.bus.call_watch = Some(s.calls_to_watch().unwrap_or_default());
        }
        let seen = match self.bus.call_watch.as_mut() {
            Some(w) => std::mem::take(&mut w.seen),
            None => return,
        };
        if let Some(r) = s.rumble(&self.bus, &seen) {
            if !self.hurrying && !self.rewinding {
                self.host.rumble(r);
            }
        }
    }

    /// The host runs unpaced while the game module drives the game ([`Host::hurry`]).
    pub fn hurry(&mut self, on: bool) {
        self.hurrying = on;
        self.host.hurry(on);
    }

    /// The game module makes objects as far as the view reaches, when the host asks for it and
    /// the game is waiting for the next frame.
    fn objects_for_view(&mut self) {
        let Some((w, h)) = self.host.view() else {
            return;
        };
        if !self.host.wide_objects() || !self.bus.halted || !self.bus.ppu.on() {
            return;
        }
        let beyond = (
            w.saturating_sub(rc_hw::SCREEN_W) / 2,
            h.saturating_sub(rc_hw::SCREEN_H) / 2,
        );
        // The screen kept off the middle (at a level's side): the larger side (the other one
        // lies beyond the room, where nothing is made).
        let beyond = match &self.wide {
            Some(v) if (v.width, v.height) == (w, h) => {
                (v.inner_x.max(w - rc_hw::SCREEN_W - v.inner_x), beyond.1)
            }
            _ => beyond,
        };
        if beyond == (0, 0) {
            return;
        }
        if let Some(s) = &mut self.surroundings {
            s.objects_for_view(&mut self.bus, beyond);
        }
    }

    /// The wider view, when the host asks for one: the picture in the middle, the game's
    /// surroundings around it (without them the screen's own background continued, or bars).
    /// Whether there is one to show.
    fn draw_wide(&mut self) -> bool {
        let Some((w, h)) = self.host.view() else {
            return false;
        };
        if (w, h) == (rc_hw::SCREEN_W, rc_hw::SCREEN_H) {
            return false;
        }
        let view = match &mut self.wide {
            Some(v) if (v.width, v.height) == (w, h) => v,
            slot => slot.insert(rc_hw::wide::Wide::new(w, h)),
        };
        let bus = &*self.bus;
        let origin = if bus.ppu.on() {
            self.surroundings.as_mut().and_then(|s| s.origin(bus))
        } else {
            None
        };
        // A blank screen (off, or one colour between scenes) without the game's map: the whole
        // view as it is, in its colour, not a blank picture between bars.
        let picture = &bus.ppu.picture;
        let blank = origin.is_none() && picture.iter().all(|&p| p == picture[0]);
        // A screen without the game's map (the title, menus): its own background continued,
        // unless the game module wants it as it is (a story scene).
        let original = self
            .surroundings
            .as_ref()
            .is_some_and(|s| s.original_only(bus));
        let mut screen = match origin {
            None if bus.ppu.on() && !blank && !original => {
                let texture = |shape: u64| {
                    self.surroundings
                        .as_ref()
                        .is_some_and(|s| s.frame_texture(shape))
                };
                let row_texture = |shape: u64| {
                    self.surroundings
                        .as_ref()
                        .is_some_and(|s| s.row_texture(shape))
                };
                ScreenFill::of(bus, &texture, &row_texture)
            }
            _ => None,
        };
        // A side that fitted a moment ago still continues: while a screen scrolls (the golf's
        // courses) the game rewrites the map beside it, which then fits for a frame or so not.
        let now = self.frames;
        match screen.as_mut() {
            Some(s) => {
                for (fits, seen) in [&mut s.left_fits, &mut s.right_fits]
                    .into_iter()
                    .zip(self.fill_fit.iter_mut())
                {
                    if *fits {
                        *seen = now;
                    } else if *seen != 0 && now - *seen <= FIT_HOLD {
                        *fits = true;
                    }
                }
            }
            None => self.fill_fit = [0; 2],
        }
        // The texture seen before, while its cells still have its shape: kept once seen in rows
        // of both parities (a texture alternating by row), taken where the screen shows less.
        let both = |t: &[TextureCell]| {
            t.iter().any(|((_, y), _)| y.rem_euclid(2) == 0)
                && t.iter().any(|((_, y), _)| y.rem_euclid(2) == 1)
        };
        match screen.as_mut() {
            Some(s) if both(&s.texture) => self.fill_texture = s.texture.clone(),
            Some(s) => {
                let lcdc = bus.ppu.lcdc;
                let still = !self.fill_texture.is_empty()
                    && self.fill_texture.iter().all(|&(_, c)| {
                        let shape = cell_shape(bus.vram_banks(), lcdc, c);
                        self.surroundings
                            .as_ref()
                            .is_some_and(|x| x.frame_texture(shape) || x.row_texture(shape))
                    });
                if still {
                    s.texture = self.fill_texture.clone();
                } else {
                    self.fill_texture = s.texture.clone();
                }
            }
            None => self.fill_texture.clear(),
        }
        let origin = origin.or(screen.as_ref().map(|s| s.origin));
        let surroundings = self.surroundings.as_deref();
        let cell = |cx: i32, cy: i32| match &screen {
            Some(s) => s.cell(bus, cx, cy),
            None => surroundings.and_then(|s| s.cell(bus, cx, cy)),
        };
        let sprites = match (origin, surroundings) {
            (Some(_), Some(s)) => s.sprites(bus),
            _ => Vec::new(),
        };
        // OAM's places are the hardware's only where the game keeps no map (see `Wide`).
        view.objects_beside = screen.is_some();
        // Within a level, a view wider than the screen keeps inside the room's sides.
        let sides = match (origin, &screen) {
            (Some(_), None) => surroundings.and_then(|s| s.sides()),
            _ => None,
        };
        view.inner_x = screen_place(
            view.width,
            self.host.view_margin(),
            origin.map_or(0, |o| o.0),
            sides,
        );
        let border = if blank {
            picture[0]
        } else {
            fade_border(&picture[..])
        };
        bus.ppu
            .draw_wide(bus.vram_banks(), view, origin, &cell, &sprites, border);
        // The objects, when the host wants them and the PPU recorded this whole frame for them
        // (with the screen off there is nothing under them).
        let want = self.host.wants_objects();
        view.objects = if want && bus.ppu.on() {
            rc_hw::objects::Objects::capture(&bus.ppu, bus.vram_banks()).map(|mut o| {
                if let (Some(_), None, Some(s)) = (origin, &screen, surroundings) {
                    o.anchors = s.anchors(&o.oam);
                }
                o
            })
        } else {
            None
        };
        self.bus.ppu.set_under(want);
        true
    }

    pub fn save(&mut self) {
        self.battery.save(self.bus.sram());
        self.bus.sram_dirty = false;
        self.bus.save_due = false;
        self.since_save = 0;
    }
}

/// A frame texture's cell: its place (cell column and row) and (tile, attributes).
type TextureCell = ((i32, i32), (u8, u8));

/// A screen the game keeps no map of (the title, menus) continued from its own background: to the
/// sides the BG map itself, which wraps every 256 pixels (the title's hills run on there), above
/// and below the cell the screen's top and bottom row show most (sky, ground), not those rows
/// again (they hold text). A side whose map beyond the screen does not look like the screen
/// (cells the same row on screen lacks: the temple's map holds other things there) gets bars,
/// but for the rows of a band across the screen ([`Band`]: the treasures' screen's top and
/// bottom), which run on to the view's edges.
struct ScreenFill {
    origin: (i32, i32),
    map: usize,
    /// The cell columns the screen shows, and whether each side continues.
    left: i32,
    right: i32,
    left_fits: bool,
    right_fits: bool,
    /// The first and last cell rows the screen shows, and what continues beyond each.
    top: i32,
    bottom: i32,
    above: (u8, u8),
    below: (u8, u8),
    /// The cells of a frame texture (the game module names its tiles) on and around the screen,
    /// by place: what continues where the map does not, and above and below.
    texture: Vec<TextureCell>,
    /// Per cell row from `top`, the band it is part of, if any.
    bands: Vec<Option<Band>>,
}

/// A row of a band across the screen, run on beside it where the map does not: one that repeats
/// a few cells all across the screen (a zigzag edge), or one between such rows whose cells at
/// each side are one (the band's plain middle, where text stands), continued with those.
#[derive(Debug, Clone, PartialEq)]
enum Band {
    /// The cells of one period from the column `ScreenFill::left` on.
    Repeats(Vec<(u8, u8)>),
    /// The cell left and right.
    Plain((u8, u8), (u8, u8)),
}

/// The longest period of a repeating band row, in cells.
const BAND_PERIOD: usize = 4;

/// The bands of the screen's rows (`rows`: each row's cells across the screen, from the top).
fn bands(rows: &[Vec<(u8, u8)>]) -> Vec<Option<Band>> {
    let repeats = |r: &[(u8, u8)]| {
        (1..=BAND_PERIOD)
            .find(|&p| r.len() >= 2 * p && (p..r.len()).all(|i| r[i] == r[i - p]))
            .map(|p| r[..p].to_vec())
    };
    let mut out: Vec<Option<Band>> = rows.iter().map(|r| repeats(r).map(Band::Repeats)).collect();
    // Plain rows between two repeating ones (through other plain rows).
    let plain = |r: &[(u8, u8)]| {
        let n = r.len();
        (n >= 4 && r[0] == r[1] && r[n - 1] == r[n - 2]).then(|| Band::Plain(r[0], r[n - 1]))
    };
    let mut i = 0;
    while i < rows.len() {
        if out[i].is_some() {
            i += 1;
            continue;
        }
        let run = (i..rows.len()).take_while(|&j| out[j].is_none() && plain(&rows[j]).is_some());
        let end = run.last().map_or(i, |j| j + 1);
        let closed =
            i > 0 && end < rows.len() && end > i && out[end].is_some() && out[i - 1].is_some();
        if closed {
            for j in i..end {
                out[j] = plain(&rows[j]);
            }
        }
        i = end.max(i + 1);
    }
    out
}

/// How many map columns beyond the screen are looked at, and the share of their cells the same
/// row on screen must show for the side to continue.
const FIT_COLUMNS: i32 = 4;
const FIT_SHARE: f32 = 0.8;
/// Frames a side that fitted keeps continuing when it fits no more.
const FIT_HOLD: u64 = 8;
/// The fewest cells of a row texture side by side that count as the texture.
const ROW_RUN: usize = 8;
/// Cell rows beyond the screen's top and bottom (in the BG map) looked at for the frame texture;
/// with the screen's 19 rows this stays inside the map's 32 (no cell seen twice).
const TEXTURE_BEYOND: i32 = 2;

impl ScreenFill {
    fn of(
        bus: &Bus,
        frame_texture: &dyn Fn(u64) -> bool,
        row_texture: &dyn Fn(u64) -> bool,
    ) -> Option<ScreenFill> {
        // (LCDC's bit 0 does not turn the background off on the CGB: it only gives up its
        // priority over objects.)
        let p = &bus.ppu;
        let map = if p.lcdc & 8 != 0 { 0x1c00 } else { 0x1800 };
        let (scx, scy) = (i32::from(p.scx), i32::from(p.scy));
        let (w, h) = (rc_hw::SCREEN_W as i32, rc_hw::SCREEN_H as i32);
        let vram = bus.vram_banks();
        // Each line as it was scrolled (raster effects scroll lines apart): its cell row and the
        // cell columns it showed.
        let line = |sy: i32| {
            let (start, end, ly) = p.line_scroll(sy as usize);
            let row = (i32::from(ly) + sy).div_euclid(8);
            (
                row,
                i32::from(start).div_euclid(8),
                (i32::from(end) + w - 1).div_euclid(8),
            )
        };
        let (top, top_left, top_right) = line(0);
        let (bottom, bottom_left, bottom_right) = line(h - 1);
        let left = scx.div_euclid(8);
        let right = (scx + w - 1).div_euclid(8);
        // Whether the map's columns beside the screen look like a continuation: their cells are
        // found in the same line's row on screen (every fourth line looked at).
        let fits = |right_side: bool| {
            let (mut found, mut all) = (0usize, 0usize);
            for sy in (0..h).step_by(4) {
                let (row, l, r) = line(sy);
                let on_screen: std::collections::HashSet<(u8, u8)> =
                    (l..=r).map(|cx| ring(vram, map, cx, row)).collect();
                let beside = if right_side {
                    r + 1..=r + FIT_COLUMNS
                } else {
                    l - FIT_COLUMNS..=l - 1
                };
                for cx in beside {
                    all += 1;
                    found += usize::from(on_screen.contains(&ring(vram, map, cx, row)));
                }
            }
            found as f32 >= FIT_SHARE * all as f32
        };
        let most = |row: i32, cols: std::ops::RangeInclusive<i32>| {
            let mut counts: std::collections::HashMap<(u8, u8), usize> = Default::default();
            for cx in cols {
                *counts.entry(ring(vram, map, cx, row)).or_default() += 1;
            }
            // The most common; of equals, the smallest, so the choice never wavers.
            counts
                .into_iter()
                .max_by_key(|&(c, n)| (n, std::cmp::Reverse(c)))
                .map(|(c, _)| c)
                .unwrap_or_default()
        };
        // The frame texture's cells on screen and in the map's rows just above and below it: a
        // screen scrolled to show a bar (the map's menu) may keep a single row of it, one parity
        // of a texture that alternates by row, while the map holds the next rows below. (Not
        // the columns beside it: the map's columns there hold other pictures, the same tiles in
        // other palettes.)
        let mut texture = Vec::new();
        for cy in top - TEXTURE_BEYOND..=bottom + TEXTURE_BEYOND {
            let row: Vec<(u8, u8)> = (left..=right).map(|cx| ring(vram, map, cx, cy)).collect();
            let shapes: Vec<u64> = row.iter().map(|&c| cell_shape(vram, p.lcdc, c)).collect();
            // A row texture's cells in runs of at least `ROW_RUN`.
            let mut in_run = vec![false; shapes.len()];
            let mut i = 0;
            while i < shapes.len() {
                let n = shapes[i..].iter().take_while(|&&s| row_texture(s)).count();
                if n >= ROW_RUN {
                    in_run[i..i + n].fill(true);
                }
                i += n.max(1);
            }
            for (((cx, c), s), run) in (left..=right).zip(row).zip(shapes).zip(in_run) {
                if frame_texture(s) || run {
                    texture.push(((cx, cy), c));
                }
            }
        }
        let rows: Vec<Vec<(u8, u8)>> = (top..=bottom)
            .map(|cy| (left..=right).map(|cx| ring(vram, map, cx, cy)).collect())
            .collect();
        Some(ScreenFill {
            bands: bands(&rows),
            texture,
            origin: (scx, scy),
            map,
            left,
            right,
            left_fits: fits(false),
            right_fits: fits(true),
            top,
            bottom,
            above: most(top, top_left..=top_right),
            below: most(bottom, bottom_left..=bottom_right),
        })
    }

    /// The frame texture at (cx, cy) beyond the screen: the nearest texture cell on screen in a
    /// row and column of the same parity (a texture of two cells either way, as the tutorial's
    /// checks, runs on), else in a row of the same parity (one whose columns are alike, as the
    /// map's); none without a texture.
    fn texture_at(&self, cx: i32, cy: i32) -> Option<(u8, u8)> {
        let (nx, ny) = (
            cx.clamp(self.left, self.right),
            cy.clamp(self.top, self.bottom),
        );
        let nearest = |same_column: bool| {
            self.texture
                .iter()
                .filter(|((x, y), _)| {
                    (y - cy).rem_euclid(2) == 0 && (!same_column || (x - cx).rem_euclid(2) == 0)
                })
                .min_by_key(|((x, y), _)| ((y - ny).abs(), (x - nx).abs(), *y, *x))
                .map(|&(_, c)| c)
        };
        nearest(true).or_else(|| nearest(false))
    }

    fn cell(&self, bus: &Bus, cx: i32, cy: i32) -> Option<(u8, u8)> {
        let outside = (cx < self.left && !self.left_fits) || (cx > self.right && !self.right_fits);
        if outside && self.texture.is_empty() {
            let band = usize::try_from(cy - self.top)
                .ok()
                .and_then(|i| self.bands.get(i));
            return match band {
                Some(Some(Band::Repeats(cells))) => {
                    Some(cells[(cx - self.left).rem_euclid(cells.len() as i32) as usize])
                }
                Some(Some(Band::Plain(l, r))) => Some(if cx < self.left { *l } else { *r }),
                _ => None,
            };
        }
        if outside || ((cy < self.top || cy > self.bottom) && !self.texture.is_empty()) {
            return self.texture_at(cx, cy);
        }
        Some(if cy < self.top {
            self.above
        } else if cy > self.bottom {
            self.below
        } else {
            ring(bus.vram_banks(), self.map, cx, cy)
        })
    }
}

/// The BG map's cell (tile, attributes) at a cell position, the map wrapping every 32 cells.
/// A BG map cell's tile shape: FNV-1a 64 of its 16 bytes (as `TileKey::shape_hash`), from the tile
/// data LCDC selects and the VRAM bank its attributes name.
fn cell_shape(vram: &rc_hw::ppu::Vram, lcdc: u8, (tile, attr): (u8, u8)) -> u64 {
    let base = if lcdc & 0x10 != 0 {
        usize::from(tile) * 16
    } else {
        (0x1000 + i32::from(tile as i8) * 16) as usize
    };
    let at = base + if attr & 8 != 0 { 0x2000 } else { 0 };
    vram[at..at + 16]
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
        })
}

fn ring(vram: &rc_hw::ppu::Vram, map: usize, cx: i32, cy: i32) -> (u8, u8) {
    let at = map + (cy.rem_euclid(32) * 32 + cx.rem_euclid(32)) as usize;
    (vram[at], vram[0x2000 + at])
}

/// The bars' colour where the view has no world (beside a room narrower than the view, around a
/// screen without a map): black, as the black of the picture is during a fade. A fade to white or
/// from black takes the whole palette along, black too; the picture's darkest colour, when it is
/// a grey, is what black has become, and the bars follow it, so they fade with the picture
/// instead of leaving a 4:3 box of it in black. A picture whose darkest colour is not grey has
/// no black to follow: black bars.
fn fade_border(picture: &[u32]) -> u32 {
    let lum = |p: u32| 3 * ((p >> 16) & 0xff) + 6 * ((p >> 8) & 0xff) + (p & 0xff);
    let darkest = picture.iter().copied().min_by_key(|&p| lum(p)).unwrap_or(0);
    let (r, g, b) = (
        (darkest >> 16) & 0xff,
        (darkest >> 8) & 0xff,
        darkest & 0xff,
    );
    if r.abs_diff(g) <= 8 && g.abs_diff(b) <= 8 && r.abs_diff(b) <= 8 {
        darkest
    } else {
        0
    }
}

/// At an instruction boundary whose deadline passed, the same for the interpreter and lifted
/// code: the hardware catches up (a finished picture goes to the host), a pending interrupt is
/// entered (`pc` is pushed and set to the vector), `ei` takes effect. Returns true when an
/// interrupt was entered.
pub fn service(c: &mut Cpu, x: &mut Ctx) -> bool {
    x.bus.catch_up(c);
    if x.bus.frame_ready {
        x.bus.frame_ready = false;
        x.frame(c);
    }
    service_end(c, x)
}

/// The rest of [`service`] after the frame: where a rewind's state was taken.
fn service_end(c: &mut Cpu, x: &mut Ctx) -> bool {
    let entered = interp::interrupt(c, &mut x.bus);
    if c.ime_delay != 0 {
        c.ime_delay = 0;
        c.ime = 1;
    }
    x.bus.set_deadline(c);
    if x.stop {
        c.deadline = 0;
    }
    entered
}

/// Once a run stopped (lifted code unwound): the state a rewind asked for put back, and the
/// service it was taken in finished. Whether to run on (the run did not stop for another reason).
pub fn rewound(c: &mut Cpu, x: &mut Ctx) -> bool {
    if !std::mem::take(&mut x.restore) {
        return false;
    }
    if let Some(h) = &x.history {
        if h.restore(c, &mut x.bus) {
            if let Some(w) = &mut x.bus.call_watch {
                w.seen.clear();
            }
            x.music_from = x.bus.apu.now();
            service_end(c, x);
        }
    }
    x.stop = x.quit || x.frames >= x.frame_limit || x.teleport.is_some();
    if x.stop {
        c.deadline = 0;
    }
    !x.stop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_rows_run_on_the_plain_ones_only_between_repeating_ones() {
        let zig: Vec<(u8, u8)> = (0..20).map(|i| (4 + (i % 4) as u8, 3)).collect();
        let mut text = vec![(0, 0); 20];
        text[5] = (0x10, 1);
        let mut picture: Vec<(u8, u8)> = (0..20).map(|i| (0x30 + i as u8, 2)).collect();
        picture[0] = (3, 2);
        picture[19] = (3, 2);
        let rows = vec![
            zig.clone(),
            text.clone(),
            zig.clone(),
            picture,
            text.clone(),
            zig.clone(),
        ];
        let b = bands(&rows);
        let repeat = Some(Band::Repeats(zig[..4].to_vec()));
        assert_eq!(b[0], repeat);
        assert_eq!(
            b[1],
            Some(Band::Plain((0, 0), (0, 0))),
            "between two zigzags"
        );
        assert_eq!(b[2], repeat);
        assert_eq!(b[3], None, "a picture's row");
        assert_eq!(b[4], None, "plain, but not between repeating rows");
        assert_eq!(b[5], repeat);
    }

    fn fill(texture: Vec<((i32, i32), (u8, u8))>) -> ScreenFill {
        ScreenFill {
            origin: (0, 0),
            map: 0x1800,
            left: 0,
            right: 19,
            left_fits: false,
            right_fits: false,
            top: 0,
            bottom: 17,
            above: (0, 0),
            below: (0, 0),
            texture,
            bands: Vec::new(),
        }
    }

    #[test]
    fn a_frame_texture_runs_on_beside_the_screen_by_parity() {
        // Checks of two tiles either way at the bottom left: beside the screen they alternate on
        // in both directions, in every row.
        let f = fill(vec![
            ((0, 12), (1, 0)),
            ((1, 12), (2, 0)),
            ((0, 13), (2, 0)),
            ((1, 13), (1, 0)),
        ]);
        assert_eq!(f.texture_at(-1, 12), Some((2, 0)));
        assert_eq!(f.texture_at(-2, 12), Some((1, 0)));
        assert_eq!(f.texture_at(-1, 3), Some((1, 0)));
        assert_eq!(f.texture_at(25, 2), Some((2, 0)));
        assert_eq!(f.texture_at(-3, -1), Some((1, 0)), "above the screen too");
        // A texture whose columns are alike (one column on screen): every column takes it.
        let f = fill(vec![((0, 15), (7, 0)), ((0, 16), (7, 0x60))]);
        assert_eq!(f.texture_at(-1, 3), Some((7, 0)));
        assert_eq!(f.texture_at(-2, 4), Some((7, 0x60)));
        assert_eq!(fill(Vec::new()).texture_at(-1, 3), None, "no texture: bars");
    }

    #[test]
    fn the_screen_keeps_the_view_inside_a_rooms_sides() {
        // A 16:9 view (256 wide, 48 each side), no margin; a room from x 0 to 1000.
        let room = Some((0, 1000));
        assert_eq!(screen_place(256, 0, 500, None), 48, "no sides: the middle");
        assert_eq!(
            screen_place(256, 0, 500, room),
            48,
            "far from the sides: the middle"
        );
        assert_eq!(
            screen_place(256, 0, 48, room),
            48,
            "just at the side: the middle"
        );
        assert_eq!(
            screen_place(256, 0, 20, room),
            20,
            "near the left: the view starts there"
        );
        assert_eq!(screen_place(256, 0, 0, room), 0, "at the left");
        assert_eq!(screen_place(256, 0, 840, room), 96, "at the right");
        assert_eq!(screen_place(256, 0, 820, room), 76, "near the right");
        assert_eq!(
            screen_place(256, 0, 50, Some((0, 200))),
            48,
            "a narrow room: the middle"
        );
        assert_eq!(
            screen_place(160, 0, 0, room),
            0,
            "the original's width: as it is"
        );
        // With a margin (16 each side), kept off the shown part's edge by it.
        assert_eq!(
            screen_place(288, 16, 0, room),
            16,
            "at the left, the margin beside"
        );
        assert_eq!(screen_place(288, 16, 500, room), 64, "the middle");
        assert_eq!(
            screen_place(192, 16, 0, room),
            16,
            "the original's width with a margin"
        );
        // A camera outside its room: the middle.
        assert_eq!(screen_place(256, 0, -10, room), 48);
        // Wherever the view is not kept in, the middle as before.
        for x in [100, 300, 700] {
            assert_eq!(screen_place(256, 0, x, room), (256 - 160) / 2);
        }
    }
}
