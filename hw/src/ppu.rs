// SPDX-License-Identifier: MIT
//! The Color Game Boy's picture processing unit, in CGB mode.
//!
//! Driven lazily: [`Ppu::advance`] runs from one mode change to the next up to a given dot, so the
//! cost is a few steps per line, not one per dot. A line is drawn into the picture as mode 3 ends;
//! a register written during mode 3 first draws the pixels before the write with the old value
//! ([`Ppu::before_write`]), so raster effects inside a line come out where the hardware puts them.
//! The runtime keeps the PPU caught up at every line's end while the screen is on (see
//! [`Ppu::next_event`]), so writes to VRAM between two catch-ups never reach lines already shown.

use crate::color::Colors;
use crate::tiles::{self, TileFrame, TileKey};
use crate::{DOTS_PER_FRAME, DOTS_PER_LINE, SCREEN_H, SCREEN_W};

/// Interrupt bits in IF.
pub const IRQ_VBLANK: u8 = 1;
pub const IRQ_STAT: u8 = 2;

const MODE2_DOTS: u64 = 84;
/// How long LY reads 153 on the last line before it reads 0 (Pan Docs, "LY = 153 quirk").
const LY153_DOTS: u64 = 4;
/// Mode 3's length without scrolling, objects or the window: 172 dots of fetching that began at
/// dot 81, so it ends 169 dots after STAT shows mode 3 (to the dot: mooneye's
/// `intr_2_mode0_timing_sprites` pins it, the other timing tests allow it).
const MODE3_DOTS: u64 = 169;

/// What a catch-up produced besides interrupts.
#[derive(Debug, Default, Clone, Copy)]
pub struct Events {
    /// IF bits raised.
    pub irq: u8,
    /// A picture is complete (the PPU entered VBlank, or a frame's time passed with the screen off).
    pub frame: bool,
    /// HBlanks entered on visible lines (for HBlank HDMA), at most one per catch-up in practice.
    pub hblanks: u32,
}

pub struct Ppu {
    pub lcdc: u8,
    /// The writable bits of STAT (3–6).
    stat_enable: u8,
    pub scy: u8,
    pub scx: u8,
    pub lyc: u8,
    /// STAT's LY=LYC bit: compared while the screen is on, kept as it was while it is off.
    coincidence: bool,
    pub wy: u8,
    pub wx: u8,
    /// DMG palettes: kept for reads only (CGB mode colours from palette RAM).
    pub bgp: u8,
    pub obp0: u8,
    pub obp1: u8,
    pub bcps: u8,
    pub ocps: u8,
    pub opri: u8,
    /// 8 BG and 8 object palettes of 4 colours, RGB555 little-endian.
    pub bg_pal: [u8; 64],
    pub obj_pal: [u8; 64],
    pub oam: [u8; 160],
    /// Every object on a line drawn, not the hardware's first ten (a setting: the original's
    /// objects vanish for a frame where more than ten share a line). Timing stays the ten's.
    pub all_objects: bool,

    /// The dot the PPU is caught up to (absolute).
    now: u64,
    /// The dot at which the current line began.
    line_start: u64,
    pub ly: u8,
    mode: u8,
    /// The first line after the screen was switched on: no OAM search, mode 0 until mode 3.
    first_line: bool,
    /// Whether line 143's early STAT event (mode 2's source at VBlank, 4 dots before it) is done.
    vblank_stat_done: bool,
    /// Line 153 past its first dots: LY reads 0 already (and compares as 0 with LYC).
    ly_wrapped: bool,
    /// The STAT interrupt line (its rising edge raises the interrupt).
    stat_line: bool,
    /// Mode 3 of this line ends this many dots after the line's start.
    mode3_end: u64,
    /// Pixels of this line drawn so far.
    drawn_x: usize,
    /// The window's own line counter, and whether it showed on this line.
    window_line: u8,
    window_drawn: bool,
    /// This line's objects, prepared at the start of mode 3.
    obj_color: [u8; SCREEN_W],
    obj_line_pal: [u8; SCREEN_W],
    obj_behind: [bool; SCREEN_W],
    /// Some object shows on this line.
    obj_any: bool,
    /// Final colours of the palettes, kept up to date on writes.
    bg_rgb: [u32; 32],
    obj_rgb: [u32; 32],
    colors: Colors,
    /// The picture: `0x00RRGGBB`.
    pub picture: Box<[u32; SCREEN_W * SCREEN_H]>,
    /// Screen off: when the next blank frame is due.
    off_frame_at: u64,
    /// The tile layer, when asked for.
    pub tiles: Option<Box<TileFrame>>,
    /// This line's objects as tile sources ([`tiles::pack`]), when the layer is on.
    obj_src: [u32; SCREEN_W],
    /// Per line of the last picture: SCX as the line began and as it ended, and SCY (raster
    /// effects scroll lines apart: the wider view follows them).
    line_scroll: [(u8, u8, u8); SCREEN_H],
    /// The background under the objects, when asked for ([`crate::objects`]).
    pub under: Option<Box<crate::objects::Under>>,
}

crate::state_of! {
    /// The PPU's state for a rewind: its registers, OAM, palettes and timing, not what it drew
    /// (the picture, the tile layer, the background under the objects, the line's objects: the
    /// next frame draws them again) nor the host's settings (colours, every object drawn). A
    /// rewind's state is taken as VBlank begins.
    pub struct PpuState of Ppu {
        lcdc: u8,
        stat_enable: u8,
        scy: u8,
        scx: u8,
        lyc: u8,
        coincidence: bool,
        wy: u8,
        wx: u8,
        bgp: u8,
        obp0: u8,
        obp1: u8,
        bcps: u8,
        ocps: u8,
        opri: u8,
        bg_pal: [u8; 64],
        obj_pal: [u8; 64],
        oam: [u8; 160],
        now: u64,
        line_start: u64,
        ly: u8,
        mode: u8,
        first_line: bool,
        vblank_stat_done: bool,
        ly_wrapped: bool,
        stat_line: bool,
        mode3_end: u64,
        drawn_x: usize,
        window_line: u8,
        window_drawn: bool,
        off_frame_at: u64,
    }
}

impl Ppu {
    /// Its state for a rewind ([`PpuState`]).
    pub fn state(&self) -> PpuState {
        PpuState::save(self)
    }

    /// Back to a state [`Ppu::state`] took.
    pub fn set_state(&mut self, s: &PpuState) {
        s.load(self);
        self.refresh_colors();
    }
}

impl Default for Ppu {
    fn default() -> Ppu {
        let mut p = Ppu {
            lcdc: 0x91,
            stat_enable: 0,
            scy: 0,
            scx: 0,
            lyc: 0,
            coincidence: true,
            wy: 0,
            wx: 0,
            bgp: 0xfc,
            obp0: 0xff,
            obp1: 0xff,
            bcps: 0,
            ocps: 0,
            opri: 0,
            // The boot ROM leaves the BG palettes white; object palettes are undefined.
            bg_pal: [0xff, 0x7f].repeat(32).try_into().unwrap(),
            obj_pal: [0xff, 0x7f].repeat(32).try_into().unwrap(),
            oam: [0; 160],
            all_objects: false,
            now: 0,
            line_start: 0,
            ly: 0,
            mode: 2,
            vblank_stat_done: false,
            ly_wrapped: false,
            first_line: false,
            stat_line: false,
            mode3_end: MODE2_DOTS + MODE3_DOTS,
            drawn_x: 0,
            window_line: 0,
            window_drawn: false,
            obj_color: [0; SCREEN_W],
            obj_line_pal: [0; SCREEN_W],
            obj_behind: [false; SCREEN_W],
            obj_any: false,
            bg_rgb: [0; 32],
            obj_rgb: [0; 32],
            colors: Colors::default(),
            picture: Box::new([0x00ff_ffff; SCREEN_W * SCREEN_H]),
            off_frame_at: DOTS_PER_FRAME as u64,
            tiles: None,
            under: None,
            obj_src: [tiles::NONE; SCREEN_W],
            line_scroll: [(0, 0, 0); SCREEN_H],
        };
        p.refresh_colors();
        p
    }
}

/// A byte's bits spread to every other bit (bit 7 to bit 14, ..., bit 0 to bit 0), so a tile row's
/// two bytes interleave into its eight 2-bit colour indices.
const SPREAD: [u16; 256] = {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut v = 0u16;
        let mut b = 0;
        while b < 8 {
            if i & (1 << b) != 0 {
                v |= 1 << (2 * b);
            }
            b += 1;
        }
        t[i] = v;
        i += 1;
    }
    t
};

/// VRAM as the PPU reads it: two banks of 8 KiB.
pub type Vram = [u8; 0x4000];

impl Ppu {
    pub fn on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    /// The final colours of the 8 BG and 8 object palettes (4 each, `0x00RRGGBB`).
    pub fn colors_now(&self) -> (&[u32; 32], &[u32; 32]) {
        (&self.bg_rgb, &self.obj_rgb)
    }

    /// How line `line` (0..144) of the last picture was scrolled: SCX as it began and as it
    /// ended, and SCY.
    pub fn line_scroll(&self, line: usize) -> (u8, u8, u8) {
        self.line_scroll[line.min(SCREEN_H - 1)]
    }

    pub fn mode(&self) -> u8 {
        self.mode
    }

    /// Records the tile layer from the next picture on (or stops).
    pub fn set_tile_layer(&mut self, on: bool) {
        self.tiles = on.then(Default::default);
    }

    /// Records the background under the objects from now on (or stops); kept when it already is.
    pub fn set_under(&mut self, on: bool) {
        if on != self.under.is_some() {
            self.under = on.then(Default::default);
        }
    }

    /// Picks raw or corrected colours.
    pub fn set_colors(&mut self, colors: Colors) {
        self.colors = colors;
        self.refresh_colors();
    }

    fn refresh_colors(&mut self) {
        for i in 0..32 {
            let c = |p: &[u8; 64]| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
            self.bg_rgb[i] = self.colors.rgb(c(&self.bg_pal));
            self.obj_rgb[i] = self.colors.rgb(c(&self.obj_pal));
        }
    }

    pub fn stat(&self) -> u8 {
        let coincidence = if self.coincidence { 4 } else { 0 };
        0x80 | self.stat_enable | coincidence | if self.on() { self.mode } else { 0 }
    }

    /// LY as the CPU reads it (and LYC compares): 0 with the screen off, and from a few dots
    /// into line 153 on.
    pub fn ly_read(&self) -> u8 {
        if self.on() && !self.ly_wrapped {
            self.ly
        } else {
            0
        }
    }

    /// Whether the PPU holds VRAM (mode 3): the CPU reads 0xFF and its writes are lost.
    pub fn vram_locked(&self) -> bool {
        self.on() && self.mode == 3
    }

    /// Whether the PPU holds OAM (modes 2 and 3).
    pub fn oam_locked(&self) -> bool {
        self.on() && matches!(self.mode, 2 | 3)
    }

    fn compute_stat_line(&self) -> bool {
        let e = self.stat_enable;
        if !self.on() {
            // Only the kept comparison: the modes stand still.
            return e & 0x40 != 0 && self.coincidence;
        }
        (e & 0x40 != 0 && self.coincidence)
            || (e & 0x08 != 0 && self.mode == 0)
            || (e & 0x10 != 0 && self.mode == 1)
            || (e & 0x20 != 0 && self.mode == 2)
    }

    /// Re-evaluates the STAT line; a rising edge raises the interrupt.
    fn update_stat(&mut self, ev: &mut Events) {
        if self.on() {
            self.coincidence = self.ly_read() == self.lyc;
        }
        let line = self.compute_stat_line();
        if line && !self.stat_line {
            ev.irq |= IRQ_STAT;
        }
        self.stat_line = line;
    }

    /// The next dot at which `advance` must run: the end of this line's drawing, the next
    /// line, VBlank, or a blank frame with the screen off.
    pub fn next_event(&self) -> u64 {
        if !self.on() {
            return self.off_frame_at;
        }
        if self.first_line {
            return self.line_start + MODE2_DOTS;
        }
        if self.ly < SCREEN_H as u8 && self.mode != 0 {
            if self.mode == 2 {
                return self.line_start + MODE2_DOTS;
            }
            return self.line_start + self.mode3_end;
        }
        if self.ly == SCREEN_H as u8 - 1 && !self.vblank_stat_done {
            return self.line_start + u64::from(DOTS_PER_LINE) - 4;
        }
        if self.ly == 153 && !self.ly_wrapped {
            return self.line_start + LY153_DOTS;
        }
        self.line_start + u64::from(DOTS_PER_LINE)
    }

    /// Runs to dot `to`.
    pub fn advance(&mut self, to: u64, vram: &Vram) -> Events {
        let mut ev = Events::default();
        if to <= self.now {
            return ev;
        }
        if !self.on() {
            while self.off_frame_at <= to {
                ev.frame = true;
                self.off_frame_at += u64::from(DOTS_PER_FRAME);
            }
            self.now = to;
            return ev;
        }
        loop {
            let next = self.next_event();
            if next > to {
                break;
            }
            self.now = next;
            self.step(vram, &mut ev);
        }
        self.now = to;
        ev
    }

    /// The mode change at `self.now`.
    fn step(&mut self, vram: &Vram, ev: &mut Events) {
        let visible = self.ly < SCREEN_H as u8;
        match self.mode {
            0 if self.first_line => {
                self.first_line = false;
                self.mode = 3;
                self.start_line(vram);
            }
            2 if visible => {
                self.mode = 3;
                self.start_line(vram);
            }
            3 => {
                self.draw_to(SCREEN_W, vram);
                if let Some(l) = self.line_scroll.get_mut(usize::from(self.ly)) {
                    l.1 = self.scx;
                }
                if self.window_drawn {
                    self.window_line = self.window_line.wrapping_add(1);
                }
                self.mode = 0;
                ev.hblanks += 1;
            }
            0 if self.ly == SCREEN_H as u8 - 1 && !self.vblank_stat_done => {
                // Mode 2's STAT source fires for VBlank too, a machine cycle before VBlank's own
                // interrupt (the CGB's timing; mooneye's vblank_stat_intr-C).
                self.vblank_stat_done = true;
                if self.stat_enable & 0x20 != 0 && !self.stat_line {
                    ev.irq |= IRQ_STAT;
                }
                return;
            }
            1 if self.ly == 153 && !self.ly_wrapped => {
                // LY turns 0 early on the last line.
                self.ly_wrapped = true;
            }
            _ => {
                // The next line.
                self.vblank_stat_done = false;
                self.ly_wrapped = false;
                self.line_start = self.now;
                self.ly += 1;
                if self.ly == 154 {
                    self.ly = 0;
                    self.window_line = 0;
                    if let Some(t) = &mut self.tiles {
                        t.clear();
                    }
                }
                if self.ly < SCREEN_H as u8 {
                    self.mode = 2;
                } else if self.ly == SCREEN_H as u8 {
                    self.mode = 1;
                    ev.irq |= IRQ_VBLANK;
                    ev.frame = true;
                }
            }
        }
        self.update_stat(ev);
    }

    /// LCDC written (caught up first).
    pub fn write_lcdc(&mut self, v: u8, now: u64, vram: &Vram) -> Events {
        let mut ev = Events::default();
        let was_on = self.on();
        self.before_write(now, vram);
        self.lcdc = v;
        if was_on && !self.on() {
            self.ly = 0;
            self.ly_wrapped = false;
            self.mode = 0;
            self.update_stat(&mut ev);
            self.off_frame_at = now + u64::from(DOTS_PER_FRAME);
            // The screen shows white while it is off.
            self.picture.fill(0x00ff_ffff);
            if let Some(t) = &mut self.tiles {
                t.valid = false;
            }
            ev.frame = true;
        } else if !was_on && self.on() {
            self.now = now;
            self.line_start = now;
            self.ly = 0;
            self.ly_wrapped = false;
            self.mode = 0;
            self.first_line = true;
            self.window_line = 0;
            self.vblank_stat_done = false;
            if let Some(t) = &mut self.tiles {
                t.clear();
            }
            self.update_stat(&mut ev);
        }
        ev
    }

    pub fn write_stat(&mut self, v: u8) -> Events {
        let mut ev = Events::default();
        self.stat_enable = v & 0x78;
        self.update_stat(&mut ev);
        ev
    }

    pub fn write_lyc(&mut self, v: u8) -> Events {
        let mut ev = Events::default();
        self.lyc = v;
        self.update_stat(&mut ev);
        ev
    }

    /// Before a register that affects drawing changes at dot `now`: draw this line's pixels up to
    /// where the hardware is.
    pub fn before_write(&mut self, now: u64, vram: &Vram) {
        if self.on() && self.mode == 3 {
            let into = now.saturating_sub(self.line_start + MODE2_DOTS);
            let len = (self.mode3_end - MODE2_DOTS).max(1);
            let x = (into * SCREEN_W as u64 / len) as usize;
            self.draw_to(x.min(SCREEN_W), vram);
        }
    }

    pub fn write_bcpd(&mut self, v: u8) {
        let i = (self.bcps & 0x3f) as usize;
        self.bg_pal[i] = v;
        let c = i / 2;
        self.bg_rgb[c] = self.colors.rgb(u16::from_le_bytes([
            self.bg_pal[c * 2],
            self.bg_pal[c * 2 + 1],
        ]));
        if self.bcps & 0x80 != 0 {
            self.bcps = 0x80 | ((self.bcps + 1) & 0x3f);
        }
    }

    pub fn write_ocpd(&mut self, v: u8) {
        let i = (self.ocps & 0x3f) as usize;
        self.obj_pal[i] = v;
        let c = i / 2;
        self.obj_rgb[c] = self.colors.rgb(u16::from_le_bytes([
            self.obj_pal[c * 2],
            self.obj_pal[c * 2 + 1],
        ]));
        if self.ocps & 0x80 != 0 {
            self.ocps = 0x80 | ((self.ocps + 1) & 0x3f);
        }
    }

    /// The dots objects and the window add to mode 3 (Pan Docs, "Mode 3 length"): the window 6
    /// where it begins on this line; an object 6 for its tile, and the wait for the background
    /// fetch under its left edge to finish (the pixels of that tile right of it, less 2), once per
    /// background tile; the first object at OAM x 0 11 whatever the scroll. Objects count with
    /// the layer on only, in the order of their x. All 105 cases of mooneye's
    /// `intr_2_mode0_timing_sprites` agree.
    fn mode3_extra(&self, picked: &[usize]) -> u64 {
        let ly = self.ly;
        let window_on = self.lcdc & 0x20 != 0 && ly >= self.wy && self.wx <= 166;
        let mut extra = if window_on { 6 } else { 0 };
        if self.lcdc & 2 == 0 {
            return extra;
        }
        let wx_start = i32::from(self.wx) - 7;
        // At most ten objects: sorted by x (then OAM index) in place, no allocation per line.
        let mut xs = [(0u8, 0usize); 10];
        let mut n = 0;
        for &i in picked {
            let x = self.oam[i * 4 + 1];
            if x < 168 {
                xs[n] = (x, i);
                n += 1;
            }
        }
        let xs = &mut xs[..n];
        xs.sort_unstable();
        let mut seen = [0i32; 10];
        let mut seen_n = 0;
        for &(x, _) in xs.iter() {
            let sx = i32::from(x) - 8;
            // The background or window tile under the object's left edge, and its pixels right
            // of it. One at OAM x 0 waits for a whole fetch whatever the scroll, once.
            let (tile, right) = if x == 0 {
                (-1000, 7)
            } else if window_on && sx >= wx_start {
                let wxp = sx - wx_start;
                (1000 + wxp.div_euclid(8), 7 - wxp.rem_euclid(8))
            } else {
                let bx = sx + i32::from(self.scx);
                (bx.div_euclid(8), 7 - bx.rem_euclid(8))
            };
            extra += 6;
            if !seen[..seen_n].contains(&tile) {
                seen[seen_n] = tile;
                seen_n += 1;
                extra += (right - 2).max(0) as u64;
            }
        }
        extra
    }

    /// Mode 3 begins: pick this line's objects, draw them into the line buffers, and set the
    /// length of mode 3.
    fn start_line(&mut self, vram: &Vram) {
        if let Some(l) = self.line_scroll.get_mut(usize::from(self.ly)) {
            *l = (self.scx, self.scx, self.scy);
        }
        self.drawn_x = 0;
        self.window_drawn = false;
        self.obj_color = [0; SCREEN_W];
        self.obj_any = false;
        let tall = self.lcdc & 4 != 0;
        let height = if tall { 16 } else { 8 };
        let ly = i32::from(self.ly);
        // The hardware takes the first ten objects on the line; without the limit (a setting) all
        // are drawn, while mode 3 still lasts as long as for the ten (the game sees no change).
        let mut picked = [0usize; 40];
        let mut n = 0;
        let mut ten = 0;
        for i in 0..40 {
            let y = i32::from(self.oam[i * 4]) - 16;
            if ly >= y && ly < y + height {
                picked[n] = i;
                n += 1;
                if n <= 10 {
                    ten = n;
                }
                if n == 10 && !self.all_objects {
                    break;
                }
            }
        }
        self.mode3_end =
            MODE2_DOTS + MODE3_DOTS + u64::from(self.scx & 7) + self.mode3_extra(&picked[..ten]);
        if self.lcdc & 2 == 0 {
            return;
        }
        // CGB priority: the lower OAM index wins (OPRI bit 0 clear), else the smaller x as on the
        // DMG. Taken from the highest priority down; a pixel goes to the first object that is not
        // transparent there (whether it then shows over the background is decided per pixel).
        let picked = &mut picked[..n];
        if self.opri & 1 != 0 {
            picked.sort_by_key(|&i| (self.oam[i * 4 + 1], i));
        }
        let mut taken = [false; SCREEN_W];
        for &i in picked.iter() {
            let o = &self.oam[i * 4..i * 4 + 4];
            let (y, x, mut tile, attr) = (i32::from(o[0]) - 16, i32::from(o[1]) - 8, o[2], o[3]);
            let mut row = ly - y;
            if attr & 0x40 != 0 {
                row = height - 1 - row;
            }
            if tall {
                tile &= 0xfe;
            }
            let bank = if attr & 8 != 0 { 0x2000 } else { 0 };
            let addr = bank + usize::from(tile) * 16 + row as usize * 2;
            let (lo, hi) = (vram[addr], vram[addr + 1]);
            // The 8 x 8 tile this row belongs to, for the tile layer.
            let src_id = self.tiles.as_mut().map(|t| {
                let base = bank + (usize::from(tile) + row as usize / 8) * 16;
                let pal = usize::from(attr & 7) * 4;
                let mut colors = [0u32; 4];
                colors.copy_from_slice(&self.obj_rgb[pal..pal + 4]);
                let mut data = [0u8; 16];
                data.copy_from_slice(&vram[base..base + 16]);
                t.id(TileKey {
                    data,
                    colors,
                    transparent: true,
                })
            });
            for px in 0..8 {
                let sx = x + px;
                if !(0..SCREEN_W as i32).contains(&sx) {
                    continue;
                }
                let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                let color = ((lo >> bit) & 1) | (((hi >> bit) & 1) << 1);
                let sx = sx as usize;
                if color == 0 || taken[sx] {
                    continue;
                }
                taken[sx] = true;
                self.obj_any = true;
                if let Some(id) = src_id {
                    let texel_x = if attr & 0x20 != 0 { 7 - px } else { px };
                    self.obj_src[sx] = tiles::pack_object(id, texel_x as u8, (row % 8) as u8, i);
                }
                self.obj_color[sx] = color;
                self.obj_line_pal[sx] = attr & 7;
                self.obj_behind[sx] = attr & 0x80 != 0;
            }
        }
    }

    /// Draws pixels `drawn_x..to` of the current line with the registers as they are.
    fn draw_to(&mut self, to: usize, vram: &Vram) {
        if self.ly >= SCREEN_H as u8 || to <= self.drawn_x {
            return;
        }
        let ly = self.ly;
        let row = &mut self.picture[usize::from(ly) * SCREEN_W..][..SCREEN_W];
        let window_on = self.lcdc & 0x20 != 0 && ly >= self.wy && self.wx <= 166;
        let wx_start = i32::from(self.wx) - 7;
        let mut x = self.drawn_x;
        while x < to {
            let in_window = window_on && x as i32 >= wx_start;
            let (map, px, py) = if in_window {
                self.window_drawn = true;
                let map = if self.lcdc & 0x40 != 0 {
                    0x1c00
                } else {
                    0x1800
                };
                (map, (x as i32 - wx_start) as u8, self.window_line)
            } else {
                let map = if self.lcdc & 8 != 0 { 0x1c00 } else { 0x1800 };
                (
                    map,
                    self.scx.wrapping_add(x as u8),
                    self.scy.wrapping_add(ly),
                )
            };
            let map_at = map + usize::from(py / 8) * 32 + usize::from(px / 8);
            let tile = vram[map_at];
            let attr = vram[0x2000 + map_at];
            let mut trow = usize::from(py & 7);
            if attr & 0x40 != 0 {
                trow = 7 - trow;
            }
            let base = if self.lcdc & 0x10 != 0 {
                usize::from(tile) * 16
            } else {
                (0x1000 + i32::from(tile as i8) * 16) as usize
            };
            let bank = if attr & 8 != 0 { 0x2000 } else { 0 };
            let addr = bank + base + trow * 2;
            let (mut lo, mut hi) = (vram[addr], vram[addr + 1]);
            if attr & 0x20 != 0 {
                lo = lo.reverse_bits();
                hi = hi.reverse_bits();
            }
            // The row's eight colour indices, leftmost in the top two bits.
            let bits = SPREAD[usize::from(lo)] | (SPREAD[usize::from(hi)] << 1);
            // This run: the rest of the tile, up to `to` and to where the window begins.
            let tx = usize::from(px & 7);
            let mut end = (x + 8 - tx).min(to);
            if !in_window && window_on && wx_start > x as i32 {
                end = end.min(wx_start as usize);
            }
            let pal_base = usize::from(attr & 7) * 4;
            let bg_priority = attr & 0x80 != 0;
            if let Some(t) = &mut self.tiles {
                let tbase = bank + base;
                let mut data = [0u8; 16];
                data.copy_from_slice(&vram[tbase..tbase + 16]);
                let mut colors = [0u32; 4];
                colors.copy_from_slice(&self.bg_rgb[pal_base..pal_base + 4]);
                let id = t.id(TileKey {
                    data,
                    colors,
                    transparent: false,
                });
                let flip = attr & 0x20 != 0;
                let line = usize::from(ly) * SCREEN_W;
                for k in tx..tx + (end - x) {
                    let texel_x = if flip { 7 - k } else { k };
                    let at = line + x + (k - tx);
                    t.bg[at] = tiles::pack(id, texel_x as u8, trow as u8);
                    t.obj[at] = tiles::NONE;
                }
            }
            for (i, out) in row[x..end].iter_mut().enumerate() {
                let color = usize::from((bits >> (14 - 2 * (tx + i))) as u8 & 3);
                let mut rgb = self.bg_rgb[pal_base + color];
                if let Some(u) = &mut self.under {
                    let at = usize::from(ly) * SCREEN_W + x + i;
                    u.rgb[at] = rgb;
                    u.cover[at] = u8::from(color != 0) | (u8::from(bg_priority) << 1);
                }
                if self.obj_any {
                    let xx = x + i;
                    let oc = self.obj_color[xx];
                    if oc != 0 {
                        let bg_wins = self.lcdc & 1 != 0
                            && color != 0
                            && (bg_priority || self.obj_behind[xx]);
                        if !bg_wins {
                            rgb = self.obj_rgb
                                [usize::from(self.obj_line_pal[xx]) * 4 + usize::from(oc)];
                            if let Some(t) = &mut self.tiles {
                                t.obj[usize::from(ly) * SCREEN_W + xx] = self.obj_src[xx];
                            }
                        }
                    }
                }
                *out = rgb;
            }
            x = end;
        }
        self.drawn_x = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_takes_70224_dots_and_raises_vblank_once() {
        let mut p = Ppu::default();
        let vram = [0u8; 0x4000];
        let mut frames = 0;
        let mut vblanks = 0;
        let mut hblanks = 0;
        let mut t = 0;
        while t < u64::from(DOTS_PER_FRAME) * 3 {
            t += 100;
            let ev = p.advance(t, &vram);
            frames += u32::from(ev.frame);
            vblanks += u32::from(ev.irq & IRQ_VBLANK != 0);
            hblanks += ev.hblanks;
        }
        assert_eq!(frames, 3);
        assert_eq!(vblanks, 3);
        assert_eq!(hblanks, 3 * 144);
    }

    #[test]
    fn an_eleventh_object_on_a_line_is_drawn_only_without_the_limit() {
        // Eleven 8 × 16 objects on line 0, 8 pixels apart; tile 2's top row all colour 3.
        let mut vram = [0u8; 0x4000];
        vram[32] = 0xff;
        vram[33] = 0xff;
        let line = |all: bool| {
            let mut p = Ppu {
                lcdc: 0x87,
                all_objects: all,
                ..Ppu::default()
            };
            for i in 0..11 {
                p.oam[i * 4..i * 4 + 4].copy_from_slice(&[16, 8 + 8 * i as u8, 2, 0]);
            }
            p.ly = 0;
            p.start_line(&vram);
            (p.obj_color[80], p.obj_color[72], p.mode3_end)
        };
        let (eleventh, tenth, dots) = line(false);
        assert_eq!((eleventh, tenth), (0, 3));
        let (eleventh, tenth, dots_all) = line(true);
        assert_eq!((eleventh, tenth), (3, 3));
        assert_eq!(dots, dots_all, "mode 3 lasts as long either way");
    }

    #[test]
    fn lyc_raises_stat() {
        let mut p = Ppu::default();
        let vram = [0u8; 0x4000];
        p.write_lyc(10);
        p.write_stat(0x40);
        let ev = p.advance(u64::from(DOTS_PER_LINE) * 10 + 1, &vram);
        assert_ne!(ev.irq & IRQ_STAT, 0);
        assert_eq!(p.ly, 10);
        assert_eq!(p.stat() & 4, 4);
    }

    #[test]
    fn palette_writes_increment() {
        let mut p = Ppu {
            bcps: 0x80,
            ..Ppu::default()
        };
        p.write_bcpd(0x1f);
        p.write_bcpd(0x00);
        assert_eq!(p.bcps, 0x82);
        assert_eq!(p.bg_rgb[0], p.colors.rgb(0x001f));
    }
}
