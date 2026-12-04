// SPDX-License-Identifier: MIT
//! The wider view over a whole run, on the player's dump (in `orig/`, never committed):
//! `cargo test --release -p warioland3 --no-default-features --test wide -- --ignored --nocapture`.
//! Without `RC_INPUT` the game plays its attract demo (no level with a map: only the middle is
//! checked); `RC_INPUT=@session.txt RC_WIDE_FRAMES=18400` replays a session that plays a level, and
//! then the interpolation is checked too.

use rc_platform::{Host, Input, Picture};
use rc_runtime::hw::wide::{camera_step, step_offset, Wide};
use rc_runtime::{Machine, NoBattery};
use std::cell::RefCell;
use std::rc::Rc;

/// The margin the window keeps for interpolating (`MARGIN` in the SDL shell).
const MARGIN: usize = 8;

#[derive(Default)]
struct Stats {
    frames: u64,
    with_view: u64,
    with_origin: u64,
    steps: u64,
    /// Pixels compared and equal: the view at `t = 0` against the frame before.
    compared: u64,
    equal: u64,
    /// The view's middle differs from the picture: (frame, pixels).
    wrong_middle: Option<(u64, usize)>,
    /// Frames with the objects, frames in which some moved on the screen, and the first frame
    /// whose objects composed unmoved are not the picture.
    with_objects: u64,
    objects_moved: u64,
    wrong_objects: Option<u64>,
    /// OAM entries of a group (Wario, an object) that kept their sprite from the frame before,
    /// and of those the ones whose own move is their group's step.
    grouped: u64,
    grouped_agree: u64,
}

/// A 16:9 view with the interpolation's margin, and the checks on every frame.
struct Checker {
    input: rc_platform::null::Null,
    stats: Rc<RefCell<Stats>>,
    last: Option<Wide>,
    last_oam: Option<([u8; 160], rc_runtime::hw::objects::Anchors)>,
}

/// The pixel the window shows at (`x`, `y`) of the part shown, the view moved by `offset`.
fn shown(w: &Wide, offset: (i32, i32), x: usize, y: usize) -> u32 {
    let vx = (MARGIN as i32 + offset.0 + x as i32) as usize;
    let vy = (MARGIN as i32 + offset.1 + y as i32) as usize;
    w.pixels[vy * w.width + vx]
}

impl Host for Checker {
    fn frame(
        &mut self,
        picture: &Picture,
        tiles: Option<&rc_runtime::hw::tiles::TileFrame>,
        wide: Option<&Wide>,
    ) -> Input {
        let mut s = self.stats.borrow_mut();
        s.frames += 1;
        if let Some(w) = wide {
            s.with_view += 1;
            // The middle is the picture, pixel for pixel.
            let mut wrong = 0;
            for y in 0..rc_runtime::hw::SCREEN_H {
                let row =
                    &w.pixels[(w.inner_y + y) * w.width + w.inner_x..][..rc_runtime::hw::SCREEN_W];
                let want = &picture[y * rc_runtime::hw::SCREEN_W..][..rc_runtime::hw::SCREEN_W];
                wrong += row.iter().zip(want).filter(|(a, b)| a != b).count();
            }
            if wrong != 0 && s.wrong_middle.is_none() {
                s.wrong_middle = Some((s.frames, wrong));
            }
            if w.origin.is_some() {
                s.with_origin += 1;
            }
            if let Some(o) = &w.objects {
                s.with_objects += 1;
                let mut out = vec![0u32; rc_runtime::hw::SCREEN_W * rc_runtime::hw::SCREEN_H];
                o.compose(&[(0, 0); 40], &mut out);
                if out[..] != picture[..] && s.wrong_objects.is_none() {
                    s.wrong_objects = Some(s.frames);
                }
                if let Some((last, anchors)) = &self.last_oam {
                    let steps = rc_runtime::hw::objects::object_steps(last, &o.oam, MARGIN as i32);
                    if steps.iter().any(|&d| d != (0, 0)) {
                        s.objects_moved += 1;
                    }
                    // A group's step is each of its entries' own move in the world (where the
                    // entry kept its sprite), whatever entries its frames take.
                    let camera = match (self.last.as_ref().and_then(|l| l.origin), w.origin) {
                        (Some(a), Some(b)) => Some((b.0 - a.0, b.1 - a.1)),
                        _ => None,
                    };
                    for i in 0..40 {
                        let (a, b) = (&last[i * 4..i * 4 + 4], &o.oam[i * 4..i * 4 + 4]);
                        let (Some(c), Some(x), Some(y)) = (camera, anchors[i], o.anchors[i]) else {
                            continue;
                        };
                        if x.0 != y.0 || a[2..] != b[2..] {
                            continue;
                        }
                        s.grouped += 1;
                        let moved = (
                            i32::from(b[1]) - i32::from(a[1]) + c.0,
                            i32::from(b[0]) - i32::from(a[0]) + c.1,
                        );
                        if moved == (y.1 - x.1, y.2 - x.2) {
                            s.grouped_agree += 1;
                        }
                    }
                }
                self.last_oam = Some((o.oam, o.anchors));
            }
            // The view's step (the camera's, but where the view keeps inside a room's sides).
            let last_origin = self.last.as_ref().and_then(|l| l.view_origin());
            if let Some(d) = camera_step(last_origin, w.view_origin(), MARGIN as i32) {
                s.steps += 1;
                // At the frame's end the window shows the frame itself.
                assert_eq!(step_offset(d, 1.0), (0.0, 0.0));
                // At its start, where the camera was: the frame before as it was shown, but for
                // what moved or changed in the world meanwhile.
                let (ox, oy) = step_offset(d, 0.0);
                let offset = (ox as i32, oy as i32);
                let last = self.last.as_ref().unwrap();
                let (sw, sh) = (w.width - 2 * MARGIN, w.height - 2 * MARGIN);
                for y in 0..sh {
                    for x in 0..sw {
                        s.compared += 1;
                        if shown(w, offset, x, y) == shown(last, (0, 0), x, y) {
                            s.equal += 1;
                        }
                    }
                }
            }
            match &mut self.last {
                Some(l) if (l.width, l.height) == (w.width, w.height) => l.clone_from(w),
                slot => *slot = Some(w.clone()),
            }
        } else {
            self.last = None;
        }
        drop(s);
        self.input.frame(picture, tiles, None)
    }

    fn view(&self) -> Option<(usize, usize)> {
        let (w, h) = Wide::size_for(16.0 / 9.0, 1.0);
        Some((w + 2 * MARGIN, h + 2 * MARGIN))
    }

    fn wants_objects(&self) -> bool {
        true
    }
}

#[test]
#[ignore]
fn the_view_keeps_the_picture_and_interpolates_from_the_frame_before() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("{path} missing");
        return;
    };
    let frames: u64 = std::env::var("RC_WIDE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(6000);
    let stats = Rc::new(RefCell::new(Stats::default()));
    let host = Checker {
        input: rc_platform::null::Null::default(),
        stats: stats.clone(),
        last: None,
        last_oam: None,
    };
    let mut m = Machine::new(&rom, 0x8000, Box::new(host), Box::new(NoBattery));
    m.surroundings = Some(Box::new(warioland3::wide::Levels::default()));
    m.run_interpreted_for(frames);
    let s = stats.borrow();
    let agree = s.equal as f64 / s.compared.max(1) as f64;
    eprintln!(
        "{} frames: {} with a view, {} with the world's place, {} camera steps; \
         at t = 0 {:.2} % of the pixels shown as in the frame before",
        s.frames,
        s.with_view,
        s.with_origin,
        s.steps,
        agree * 100.0
    );
    let grouped = s.grouped_agree as f64 / s.grouped.max(1) as f64;
    eprintln!(
        "objects: {} frames, {} with some moved on the screen; {:.1} % of {} entries of a group \
         moved by its step",
        s.with_objects,
        s.objects_moved,
        grouped * 100.0,
        s.grouped
    );
    assert_eq!(
        s.wrong_middle, None,
        "(frame, pixels): the middle is not the picture"
    );
    assert_eq!(
        s.wrong_objects, None,
        "the objects composed unmoved are not the picture"
    );
    assert_eq!(s.with_view, s.frames);
    if std::env::var_os("RC_INPUT").is_none() {
        return;
    }
    assert!(s.with_origin > frames / 10, "too few frames in a level");
    assert!(s.steps > 100, "too few camera steps");
    assert!(agree > 0.95, "the view at t = 0 is not the frame before");
    assert!(s.grouped > 1000, "too few entries of a group");
    assert!(
        grouped > 0.95,
        "the groups' steps are not their entries' moves"
    );
}

#[derive(Default)]
struct LayerStats {
    frames: u64,
    /// Frames whose screen has a tile layer (not those with the screen off).
    screen_layer: u64,
    with_layer: u64,
    /// The layer gives another colour than the view shows: (frame, pixels).
    wrong: Option<(u64, usize)>,
    /// The most textures (tile and patch, as `tiles = smooth` makes them) one frame draws, and
    /// two frames together (what the atlas keeps).
    most: usize,
    most_two: usize,
}

/// The largest view the settings make (21:9 at zoom 50 %, with the margin), and its tile layer
/// held to its pixels.
struct LayerChecker {
    input: rc_platform::null::Null,
    stats: Rc<RefCell<LayerStats>>,
    last: std::collections::HashSet<(rc_runtime::hw::tiles::TileKey, u64)>,
}

impl Host for LayerChecker {
    fn frame(
        &mut self,
        picture: &Picture,
        tiles: Option<&rc_runtime::hw::tiles::TileFrame>,
        wide: Option<&Wide>,
    ) -> Input {
        use rc_platform::tiles::{compose, layer_pixels, patch, patch_hash, quads, Texture};
        let mut s = self.stats.borrow_mut();
        s.frames += 1;
        if tiles.is_some_and(|t| t.valid) {
            s.screen_layer += 1;
        }
        if let Some(t) = wide.and_then(|w| w.tiles.as_ref().map(|t| (w, t))) {
            let (w, t) = t;
            s.with_layer += 1;
            let plain = |k: &rc_runtime::hw::tiles::TileKey| Texture {
                size: 8,
                pixels: k.rgba().to_vec(),
            };
            let composed = compose(t, &plain);
            let mut wrong = 0;
            for (at, &p) in w.pixels.iter().enumerate() {
                if let Some(c) = t.color(at) {
                    if c != p || composed[at] != p {
                        wrong += 1;
                    }
                }
            }
            if wrong != 0 && s.wrong.is_none() {
                s.wrong = Some((s.frames, wrong));
            }
            let mut made = std::collections::HashSet::new();
            for layer in [&t.bg, &t.obj] {
                let pixels = layer_pixels(t, layer);
                for q in quads(layer, t.width) {
                    let p = patch(&q, &pixels, t.width, &t.tiles[usize::from(q.tile)].rgba());
                    made.insert((
                        t.tiles[usize::from(q.tile)],
                        p.as_deref().map_or(0, patch_hash),
                    ));
                }
            }
            s.most = s.most.max(made.len());
            s.most_two = s.most_two.max(made.union(&self.last).count());
            self.last = made;
        } else {
            self.last.clear();
        }
        drop(s);
        self.input.frame(picture, tiles, None)
    }

    fn view(&self) -> Option<(usize, usize)> {
        let (w, h) = Wide::size_for(21.0 / 9.0, 0.5);
        Some((w + 2 * MARGIN, h + 2 * MARGIN))
    }
}

#[test]
#[ignore]
fn the_views_tile_layer_is_its_picture() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("{path} missing");
        return;
    };
    let frames: u64 = std::env::var("RC_WIDE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(6000);
    let stats = Rc::new(RefCell::new(LayerStats::default()));
    let host = LayerChecker {
        input: rc_platform::null::Null::default(),
        stats: stats.clone(),
        last: Default::default(),
    };
    let mut m = Machine::new(&rom, 0x8000, Box::new(host), Box::new(NoBattery));
    m.surroundings = Some(Box::new(warioland3::wide::Levels::default()));
    m.bus.ppu.set_tile_layer(true);
    m.run_interpreted_for(frames);
    let s = stats.borrow();
    eprintln!(
        "{} frames, {} with the view's tile layer; at most {} textures a frame, {} in two",
        s.frames, s.with_layer, s.most, s.most_two
    );
    assert_eq!(s.wrong, None, "(frame, pixels): the layer is not the view");
    assert_eq!(
        s.with_layer, s.screen_layer,
        "the view has a layer whenever the screen has"
    );
}

/// Research: the world position over a run (`RC_INPUT=@file`), and WRAM bytes that stay the same
/// in the level while matching the camera's bounds.
#[test]
#[ignore]
fn research_camera_range() {
    type Log = Rc<RefCell<Vec<(u64, Option<(i32, i32)>)>>>;
    struct Origins(Log, rc_platform::null::Null, u64);
    impl Host for Origins {
        fn frame(
            &mut self,
            p: &Picture,
            t: Option<&rc_runtime::hw::tiles::TileFrame>,
            w: Option<&Wide>,
        ) -> Input {
            self.2 += 1;
            self.0.borrow_mut().push((self.2, w.and_then(|w| w.origin)));
            self.1.frame(p, t, None)
        }
        fn view(&self) -> Option<(usize, usize)> {
            Some((256, 144))
        }
    }
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    ))
    .unwrap();
    let log = Rc::new(RefCell::new(Vec::new()));
    let host = Origins(log.clone(), rc_platform::null::Null::default(), 0);
    let mut m = Machine::new(&rom, 0x8000, Box::new(host), Box::new(NoBattery));
    m.surroundings = Some(Box::new(warioland3::wide::Levels::default()));
    let frames: u64 = std::env::var("RC_WIDE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(19000);
    m.run_interpreted_for(frames);
    if let Ok(path) = std::env::var("RC_WRAM_DUMP") {
        std::fs::write(path, m.bus.wram_banks()).unwrap();
    }
    let l = log.borrow();
    let ys: Vec<i32> = l.iter().filter_map(|(_, o)| o.map(|o| o.1)).collect();
    let xs: Vec<i32> = l.iter().filter_map(|(_, o)| o.map(|o| o.0)).collect();
    eprintln!(
        "x {}..{}, y {}..{}",
        xs.iter().min().unwrap(),
        xs.iter().max().unwrap(),
        ys.iter().min().unwrap(),
        ys.iter().max().unwrap()
    );
    for (f, o) in l.iter().step_by(250) {
        eprintln!("{f} {o:?}");
    }
}

/// Research for the glyph table (docs/PLAN.md M6b): VRAM's tiles at frame `RC_FONT_FRAME` of a run
/// (`RC_INPUT=@file`) as a sheet, 16 a row, both banks (`RC_FONT_OUT=dir`: sheet.png, hashes.txt
/// with each tile's number and shape hash). Never commit the sheet: it is the game's picture.
#[test]
#[ignore]
fn research_font_sheet() {
    let Ok(out) = std::env::var("RC_FONT_OUT") else {
        return;
    };
    let rom = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    ))
    .unwrap();
    let frame: u64 = std::env::var("RC_FONT_FRAME")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(11700);
    let mut m = Machine::new(
        &rom,
        0x8000,
        Box::new(rc_platform::null::Null::default()),
        Box::new(NoBattery),
    );
    m.run_interpreted_for(frame);
    let vram = m.bus.vram_banks();
    let tiles = 2 * 384;
    let (cols, scale) = (16, 2);
    let rows = tiles / cols;
    let (w, h) = (cols * 9 * scale, rows * 9 * scale);
    let mut px = vec![[40u8, 0, 40, 255]; w * h];
    let mut hashes = String::new();
    for t in 0..tiles {
        let base = (t / 384) * 0x2000 + (t % 384) * 16;
        let data: [u8; 16] = vram[base..base + 16].try_into().unwrap();
        let key = rc_runtime::hw::tiles::TileKey {
            data,
            colors: [0xffffff, 0xaaaaaa, 0x555555, 0],
            transparent: false,
        };
        hashes += &format!("{t:3} {}\n", key.shape_hash());
        let (cx, cy) = ((t % cols) * 9 * scale, (t / cols) * 9 * scale);
        for y in 0..8 {
            for x in 0..8 {
                let c = key.rgba()[y * 8 + x];
                for dy in 0..scale {
                    for dx in 0..scale {
                        px[(cy + y * scale + dy) * w + cx + x * scale + dx] = c;
                    }
                }
            }
        }
    }
    std::fs::write(
        format!("{out}/sheet.png"),
        rc_platform::png::encode_rgba(w, h, &px),
    )
    .unwrap();
    std::fs::write(format!("{out}/hashes.txt"), hashes).unwrap();
}

/// What drawing the view from its tiles costs the CPU a frame, as the window does it (the atlas,
/// its slots, the textures it lacks made, the corners), apart from the game's own frame:
/// `RC_INPUT=@file RC_WIDE_FRAMES=19000 cargo test --release -p warioland3 --no-default-features
/// --test wide -- --ignored tiles_cost --nocapture`. `RC_BENCH_VIEW=aspect,zoom,factor` (default
/// `2.17,100,8`: a phone's 19.5:9 screen, 1080 pixels high), `RC_BENCH_FONT=1` the outline font.
#[test]
#[ignore]
fn tiles_cost() {
    use rc_platform::atlas::Atlas;
    use rc_platform::tiles::{Mode, Textures};
    use std::time::{Duration, Instant};

    struct Bench {
        input: rc_platform::null::Null,
        view: (usize, usize),
        atlas: Atlas,
        textures: Textures,
        /// Time in the game's frames (between two calls) and in drawing, a frame each.
        game: Vec<Duration>,
        draw: Vec<Duration>,
        uploads: usize,
        left: Option<Instant>,
        /// The atlas's output, every frame's uploads, quads and corners hashed in.
        output: u64,
        /// What the frames show, wherever in the atlas: each quad's place and its texture's
        /// pixels (`slots`: the hash of each slot's).
        picture: u64,
        slots: std::collections::HashMap<u32, u64>,
    }
    impl Host for Bench {
        fn frame(
            &mut self,
            picture: &Picture,
            tiles: Option<&rc_runtime::hw::tiles::TileFrame>,
            wide: Option<&Wide>,
        ) -> Input {
            if let Some(t) = self.left {
                self.game.push(t.elapsed());
            }
            if let Some(f) = wide.and_then(|w| w.tiles.as_ref()).filter(|t| t.valid) {
                let t0 = Instant::now();
                let p = self.atlas.prepare(f, &mut self.textures);
                let c = self.atlas.corners_moved(
                    &p.quads,
                    (0.0, 0.0, 2340.0, 1080.0),
                    f.width,
                    f.height,
                    None,
                );
                self.draw.push(t0.elapsed());
                self.uploads += p.uploads.len();
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                self.output.hash(&mut h);
                for (s, t) in &p.uploads {
                    (s, t.size, &t.pixels).hash(&mut h);
                }
                for (q, s) in &p.quads {
                    (q.x, q.y, q.w, q.h, q.tile, q.slot, s).hash(&mut h);
                    for f in [q.u0, q.u1, q.v0, q.v1] {
                        f.to_bits().hash(&mut h);
                    }
                }
                for corner in &c {
                    for f in corner {
                        f.to_bits().hash(&mut h);
                    }
                }
                self.output = h.finish();
                let mut h = std::collections::hash_map::DefaultHasher::new();
                self.picture.hash(&mut h);
                for (s, t) in &p.uploads {
                    let mut th = std::collections::hash_map::DefaultHasher::new();
                    (t.size, &t.pixels).hash(&mut th);
                    self.slots.insert(*s, th.finish());
                }
                for ((q, s), corners) in p.quads.iter().zip(c.chunks(4)) {
                    (q.x, q.y, q.w, q.h, self.slots.get(s)).hash(&mut h);
                    for f in [q.u0, q.u1, q.v0, q.v1] {
                        f.to_bits().hash(&mut h);
                    }
                    for corner in corners {
                        (corner[0].to_bits(), corner[1].to_bits()).hash(&mut h);
                    }
                }
                self.picture = h.finish();
            }
            let input = self.input.frame(picture, tiles, None);
            self.left = Some(Instant::now());
            input
        }
        fn view(&self) -> Option<(usize, usize)> {
            Some(self.view)
        }
        fn wants_objects(&self) -> bool {
            true
        }
    }

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../orig/Wario Land 3 (World) (En,Ja).gbc"
    );
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("{path} missing");
        return;
    };
    let frames: u64 = std::env::var("RC_WIDE_FRAMES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(6000);
    let spec: Vec<f32> = std::env::var("RC_BENCH_VIEW")
        .unwrap_or_else(|_| "2.17,100,8".into())
        .split(',')
        .filter_map(|v| v.parse().ok())
        .collect();
    let (aspect, zoom, factor) = (spec[0], spec[1] / 100.0, spec[2] as usize);
    let (w, h) = Wide::size_for(aspect, zoom);
    let mut textures = Textures::new(Mode::Smooth, None, None);
    if std::env::var_os("RC_BENCH_FONT").is_some() {
        textures.use_outline_font();
    }
    textures.set_factor(factor);
    let stats = Rc::new(RefCell::new(None));
    struct Done(Rc<RefCell<Option<Bench>>>, Option<Bench>);
    // RC_BENCH_EXACT: every texture smoothed in its frame (the output the same each run, to
    // compare builds by its hash; the times then include all the smoothing).
    let mut atlas = Atlas::default();
    if std::env::var_os("RC_BENCH_EXACT").is_some() {
        atlas.without_time_limit();
    }
    let bench = Bench {
        input: rc_platform::null::Null::default(),
        view: (w + 2 * MARGIN, h + 2 * MARGIN),
        atlas,
        textures,
        game: Vec::new(),
        draw: Vec::new(),
        uploads: 0,
        left: None,
        output: 0,
        picture: 0,
        slots: Default::default(),
    };
    // The host goes into the machine; its numbers come back through a shared cell on drop.
    impl Drop for Done {
        fn drop(&mut self) {
            *self.0.borrow_mut() = self.1.take();
        }
    }
    impl Host for Done {
        fn frame(
            &mut self,
            p: &Picture,
            t: Option<&rc_runtime::hw::tiles::TileFrame>,
            w: Option<&Wide>,
        ) -> Input {
            self.1.as_mut().unwrap().frame(p, t, w)
        }
        fn view(&self) -> Option<(usize, usize)> {
            self.1.as_ref().unwrap().view()
        }
        fn wants_objects(&self) -> bool {
            true
        }
    }
    {
        let mut m = Machine::new(
            &rom,
            0x8000,
            Box::new(Done(stats.clone(), Some(bench))),
            Box::new(NoBattery),
        );
        m.surroundings = Some(Box::new(warioland3::wide::Levels::default()));
        m.bus.ppu.set_tile_layer(true);
        m.run_interpreted_for(frames);
    }
    let b = stats.borrow_mut().take().expect("the bench's numbers");
    let summary = |name: &str, v: &[Duration]| {
        let mut ms: Vec<f64> = v.iter().map(|d| d.as_secs_f64() * 1e3).collect();
        ms.sort_by(f64::total_cmp);
        let n = ms.len().max(1);
        let avg = ms.iter().sum::<f64>() / n as f64;
        let at = |q: f64| {
            ms.get(((n as f64 * q) as usize).min(n - 1))
                .copied()
                .unwrap_or(0.0)
        };
        let over = ms.iter().filter(|&&m| m > 8.0).count();
        eprintln!(
            "{name}: {} frames, {avg:.2} ms on average, median {:.2}, 95 % {:.2}, 99 % {:.2}, most {:.2}; {over} over 8 ms",
            ms.len(),
            at(0.5),
            at(0.95),
            at(0.99),
            ms.last().copied().unwrap_or(0.0)
        );
    };
    eprintln!("view {w}x{h} (+{MARGIN} around), factor {factor}");
    summary("game (interpreted)", &b.game);
    summary("tiles", &b.draw);
    eprintln!(
        "{} textures made; the output's hash {:016x}, the picture's {:016x}",
        b.uploads, b.output, b.picture
    );
}
