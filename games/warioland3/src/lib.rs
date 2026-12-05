// SPDX-License-Identifier: MIT
//! The Wario Land 3 shell: finds the player's cartridge image, checks it against the manifest and
//! runs it. A library, so Android can load it as `libmain.so` (SDL's `SDLActivity` calls
//! `SDL_main`) and the Switch link it as a static library (libnx's start calls `main`);
//! `main.rs` is the program elsewhere.
//!
//! It runs the native code a package carries, else the lifted Rust built in, else the interpreter.

use rc_manifest::Catalog;
use rc_platform::Options;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub mod names;
pub mod progress;
pub mod rumble;
pub mod teleport;
pub mod wide;

const MANIFEST: &str = include_str!("../game.toml");

// The shards define the lifted functions the table names; linking them in is all they need.
use warioland3_shard_00 as _;
use warioland3_shard_01 as _;
use warioland3_shard_02 as _;
use warioland3_shard_03 as _;
use warioland3_shard_04 as _;
use warioland3_shard_05 as _;
use warioland3_shard_06 as _;
use warioland3_shard_07 as _;

/// The lifted code's table, when `recomp lift` made it (generated/, never committed).
#[cfg(rc_lifted)]
mod lifted {
    #![allow(clippy::all)]
    include!(concat!(env!("RC_GENERATED"), "/table.rs"));
}

/// iOS runs only code the program was signed with: the converter writes the game's code into
/// this section of the program (`rc_convert::macho`), and a sideloading tool signs it. Zeros in
/// the shell: 16 MiB, page aligned (the game's ARM64 code is about 6.3 MB).
#[cfg(target_os = "ios")]
#[repr(C, align(16384))]
struct CodeSection([u8; 16 << 20]);

#[cfg(target_os = "ios")]
#[used]
#[link_section = "__TEXT,__rcode,regular,pure_instructions"]
static CODE_SECTION: CodeSection = CodeSection([0; 16 << 20]);

/// The Switch gives homebrew no memory it may make executable (no JIT): the converter writes the
/// game's code into this section of the program's text segment (`rc_convert::nro`), which the
/// homebrew loader maps executable with the rest of it. 16 MiB, page aligned; the first bytes
/// mark it for the converter (`RCSPACE\0` and the size, `rc_convert::nro::SPACE_MAGIC`), zeros
/// else (the game's ARM64 code is about 6.3 MB).
#[cfg(target_os = "horizon")]
const SWITCH_CODE: usize = 16 << 20;

#[cfg(target_os = "horizon")]
#[repr(C, align(4096))]
struct SwitchCode {
    mark: [u8; 16],
    rest: [u8; SWITCH_CODE - 16],
}

#[cfg(target_os = "horizon")]
#[used]
#[link_section = ".text.rcode"]
static CODE_SECTION: SwitchCode = SwitchCode {
    mark: switch_mark(),
    rest: [0; SWITCH_CODE - 16],
};

#[cfg(target_os = "horizon")]
const fn switch_mark() -> [u8; 16] {
    let mut m = [0u8; 16];
    let magic = *b"RCSPACE\0";
    let size = (SWITCH_CODE as u32).to_le_bytes();
    let mut i = 0;
    while i < 8 {
        m[i] = magic[i];
        i += 1;
    }
    while i < 12 {
        m[i] = size[i - 8];
        i += 1;
    }
    m
}

/// The native code the converter put into the program itself (iOS, the Switch).
fn native_in_program() -> Option<rc_runtime::native::Loaded> {
    #[cfg(target_os = "ios")]
    {
        // Read through a volatile pointer: the compiler sees zeros in the static, the program
        // file holds what the converter wrote.
        let section: &'static [u8] = {
            let p = std::ptr::addr_of!(CODE_SECTION.0);
            // SAFETY: the static lives for the program; it is only read.
            unsafe { &*std::ptr::read_volatile(&p) }
        };
        let blob = rc_runtime::native::section_blob(section, rc_runtime::native::target_name()?)?;
        return rc_runtime::native::load_in_place(blob).ok();
    }
    #[cfg(target_os = "horizon")]
    {
        // Read through a volatile pointer, as on iOS: the program file holds the converter's
        // code where the compiler sees the empty section.
        let section: &'static [u8] = {
            let p = std::ptr::addr_of!(CODE_SECTION).cast::<u8>();
            // SAFETY: the static lives for the program and is SWITCH_CODE bytes; only read.
            unsafe { std::slice::from_raw_parts(std::ptr::read_volatile(&p), SWITCH_CODE) }
        };
        let blob = rc_runtime::native::section_blob(section, rc_runtime::native::target_name()?)?;
        return match rc_runtime::native::load_in_place(blob) {
            Ok(loaded) => Some(loaded),
            Err(e) => {
                eprintln!("warioland3: the code in the program: {e}");
                None
            }
        };
    }
    #[allow(unreachable_code)]
    None
}

/// The native code a package carries for this machine.
fn native_code() -> Option<(PathBuf, Vec<u8>)> {
    #[cfg(target_os = "android")]
    {
        // In the APK's assets, where SDL reads relative paths.
        let name = format!("data/code-{}.bin", rc_runtime::native::target_name()?);
        return rc_platform::sdl::load_file(&name).map(|b| (PathBuf::from(name), b));
    }
    #[allow(unreachable_code)]
    let path = match std::env::var_os("RC_CODE") {
        Some(p) => PathBuf::from(p),
        None => {
            let name = rc_runtime::native::target_name()?;
            let exe = std::env::current_exe().ok()?;
            // Inside the program (Windows: one .exe, rc_runtime::bundle), else beside it.
            let inside = format!("data/code-{name}.bin");
            if let Some(blob) = rc_runtime::bundle::file_in(&exe, &inside) {
                return Some((exe.join(inside), blob));
            }
            exe.parent()?.join("data").join(format!("code-{name}.bin"))
        }
    };
    let blob = std::fs::read(&path).ok()?;
    Some((path, blob))
}

fn register_lifted() {
    #[cfg(rc_lifted)]
    rc_runtime::lifted::register(lifted::ENTRIES);
}

const USAGE: &str = "\
warioland3 - Wario Land 3, recompiled

USAGE:
    warioland3 [OPTIONS] [ROM]

ROM is your cartridge image (.gbc); without it the program looks at $RC_ROM, then in orig/
and data/ beside the program. Settings: WarioLand3Recomp.cfg in the user directory (written with
the defaults and explanations on the first start).

OPTIONS:
    --headless        no window (scripted runs)
    --frames N        stop after N frames
    --scale N         window size as a multiple of 160x144 (default 4)
    --fullscreen      start in full screen (Alt+Enter or F11 switch)
    --integer-scale   whole multiples only
    --check           identify the ROM and stop
    --any-rom         run a cartridge the manifest does not pin (test ROMs; development)
    --licenses        print the licences of what the program is made of (a package's
                      LICENSES.txt; inside the program on Windows)";

struct Args {
    rom: Option<PathBuf>,
    headless: bool,
    frames: u64,
    check: bool,
    any_rom: bool,
    /// Command-line options over the settings file: scale, full screen, integer scaling.
    scale: Option<u32>,
    fullscreen: bool,
    integer_scale: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        rom: None,
        headless: std::env::var_os("RC_HEADLESS").is_some(),
        frames: std::env::var("RC_FRAMES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        check: false,
        any_rom: false,
        scale: None,
        fullscreen: false,
        integer_scale: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut number = |name: &str| -> Result<u64, String> {
            it.next()
                .and_then(|s| s.parse().ok())
                .ok_or(format!("{name} needs a number"))
        };
        match arg.as_str() {
            "--headless" => a.headless = true,
            "--frames" => a.frames = number("--frames")?,
            "--scale" => a.scale = Some(number("--scale")? as u32),
            "--fullscreen" => a.fullscreen = true,
            "--integer-scale" => a.integer_scale = true,
            "--check" => a.check = true,
            "--any-rom" => a.any_rom = true,
            "--licenses" => {
                match rc_runtime::bundle::own_file("LICENSES.txt").or_else(|| {
                    let exe = std::env::current_exe().ok()?;
                    std::fs::read(exe.parent()?.join("LICENSES.txt")).ok()
                }) {
                    Some(text) => println!("{}", String::from_utf8_lossy(&text)),
                    None => {
                        println!("no LICENSES.txt with this program (see LICENSES/ in the source)")
                    }
                }
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n\n{USAGE}")),
            s => a.rom = Some(PathBuf::from(s)),
        }
    }
    Ok(a)
}

/// The game's instrument map for `music = instruments` (ours: ids and program numbers).
pub const MUSIC_MAP: &str = include_str!("../../../assets/music/warioland3.toml");
/// The built-in SoundFont: the map's instruments cut out of GeneralUser GS (LICENSES/,
/// docs/DEVELOPMENT.md "Music by instruments").
pub const SOUNDFONT: &[u8] = include_bytes!("../../../assets/music/GeneralUser-GS-subset.sf2");

/// The cartridge image: the argument, `$RC_ROM`, or the first file the manifest knows in
/// `orig/` or in `data/` beside the program.
fn find_rom(arg: Option<PathBuf>, catalog: &Catalog) -> Result<(PathBuf, Vec<u8>), String> {
    #[cfg(target_os = "horizon")]
    if arg.is_none() {
        // The converter put the dump into the program's RomFS (rc_platform::horizon::start).
        let name = "romfs:/WarioLand3.gbc";
        if let Ok(bytes) = std::fs::read(name) {
            return Ok((PathBuf::from(name), bytes));
        }
    }
    #[cfg(target_os = "android")]
    if arg.is_none() {
        // The converter put the dump into the APK's assets.
        let name = "data/WarioLand3.gbc";
        if let Some(bytes) = rc_platform::sdl::load_file(name) {
            return Ok((PathBuf::from(name), bytes));
        }
    }
    if let Some(p) = arg.or_else(|| std::env::var_os("RC_ROM").map(PathBuf::from)) {
        let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        return Ok((p, bytes));
    }
    // Inside the program (Windows: one .exe, rc_runtime::bundle).
    if let Some(bytes) = rc_runtime::bundle::own_file("data/WarioLand3.gbc") {
        if catalog.identify(&bytes).is_some() {
            return Ok((PathBuf::from("data/WarioLand3.gbc"), bytes));
        }
    }
    let mut dirs = vec![PathBuf::from("orig")];
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("data"));
    }
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase);
            if !matches!(ext.as_deref(), Some("gbc" | "gb" | "cgb")) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&p) {
                if catalog.identify(&bytes).is_some() {
                    return Ok((p, bytes));
                }
            }
        }
    }
    Err("no cartridge image found: pass the path of your Wario Land 3 dump (.gbc)".into())
}

/// The developer menu's way into a level ([`teleport`]): the console started again with the
/// save so changed (the game writes it so), driven into the level unpaced.
fn teleport(
    m: &mut rc_runtime::Machine,
    t: rc_platform::Teleport,
    run: &dyn Fn(&mut rc_runtime::Machine, u64),
) {
    let sram = match teleport::save_for(m.bus.sram(), t) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("teleport: {e}");
            return;
        }
    };
    match t.target() {
        rc_platform::Target::Golf => eprintln!("teleport: mini-golf"),
        rc_platform::Target::Room(level, room, _) => {
            eprintln!("teleport: level {level}, room {room}")
        }
        rc_platform::Target::Final => eprintln!("teleport: the last fight"),
        rc_platform::Target::Level(level) => eprintln!(
            "teleport: level {level} at {}",
            if t.night { "night" } else { "day" }
        ),
    }
    m.reset(&sram);
    m.surroundings = Some(Box::new(wide::Levels::default()));
    let mut levels = wide::Levels::default();
    m.hurry(true);
    let start = m.frames;
    let mut in_level_for = 0;
    loop {
        let k = m.frames - start;
        m.buttons_override = Some(teleport::buttons_for(k, &m.bus, t));
        teleport::steer(&mut m.bus, t, in_level_for);
        run(m, 1);
        if m.quit || m.teleport.is_some() {
            break;
        }
        let in_level = rc_runtime::Surroundings::origin(&mut levels, &m.bus).is_some();
        in_level_for = if in_level { in_level_for + 1 } else { 0 };
        let there = teleport::there(&m.bus, t, in_level);
        if teleport::arrived(k, there) {
            if there {
                teleport::settle(&mut m.bus, t);
                eprintln!("teleport: there after {k} frames");
            } else {
                eprintln!("teleport: not there after {k} frames");
            }
            break;
        }
    }
    m.buttons_override = None;
    m.hurry(false);
}

/// Cartridge RAM kept as `<user dir>/WarioLand3.json` (`wl3save::json`, docs/SAVES.md): every
/// value the game keeps by name, and what the original cannot keep (when, how often, how long).
/// Without it the raw 32 KiB of `WarioLand3.sav` are read, as other programs write them; that
/// file is never written again.
struct SaveFile {
    json: PathBuf,
    loaded: Option<Vec<u8>>,
    extra: wl3save::json::Extra,
    /// The time played before this run, and when it started.
    play_before: u64,
    started: std::time::Instant,
}

impl SaveFile {
    fn open(dir: &Path) -> Result<SaveFile, String> {
        let json = dir.join("WarioLand3.json");
        let mut extra = wl3save::json::Extra::default();
        // A save renamed only half way (`replace`) is still whole beside it.
        let read = std::fs::read_to_string(&json).or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                std::fs::read_to_string(json.with_extension("json.tmp")).map_err(|_| e)
            } else {
                Err(e)
            }
        });
        let loaded = match read {
            Ok(text) => {
                // A file the game cannot read stops it here, before a save could replace it.
                let (save, e) = wl3save::json::from_json(&text).map_err(|e| {
                    format!(
                        "{}: {e} (mend it, or move it away to start again)",
                        json.display()
                    )
                })?;
                extra = e;
                Some(save.bytes)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let sav = dir.join("WarioLand3.sav");
                let bytes = std::fs::read(&sav).ok();
                if bytes.is_some() {
                    eprintln!(
                        "warioland3: {} read; the game saves into {}",
                        sav.display(),
                        json.display()
                    );
                }
                bytes
            }
            Err(e) => return Err(format!("{}: {e}", json.display())),
        };
        Ok(SaveFile {
            json,
            loaded,
            play_before: extra.play_seconds,
            extra,
            started: std::time::Instant::now(),
        })
    }
}

impl rc_runtime::Battery for SaveFile {
    fn load(&mut self) -> Option<Vec<u8>> {
        self.loaded.clone()
    }

    fn save(&mut self, data: &[u8]) {
        let Ok(save) = wl3save::Save::new(data.to_vec()) else {
            eprintln!(
                "warioland3: {} bytes of cartridge RAM: not saved",
                data.len()
            );
            return;
        };
        let e = &mut self.extra;
        e.play_seconds = self.play_before + self.started.elapsed().as_secs();
        e.writes += 1;
        e.written = Some(wl3save::json::now_utc());
        e.program = Some(concat!("warioland3 ", env!("CARGO_PKG_VERSION")).into());
        let text = wl3save::json::to_json(&save, e);
        if let Some(dir) = self.json.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Written beside and renamed, so a crash never leaves half a save.
        let tmp = self.json.with_extension("json.tmp");
        let ok = std::fs::write(&tmp, text).and_then(|()| replace(&tmp, &self.json));
        if let Err(e) = ok {
            eprintln!("warioland3: {}: {e}", self.json.display());
        }
    }
}

/// `tmp` renamed to `dest`, replacing it. The Switch's SD card refuses to rename onto a file that
/// exists, so there the old one goes first; should the program stop between the two, the next
/// start reads the save from `tmp` ([`SaveFile::open`]).
fn replace(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    match std::fs::rename(tmp, dest) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            std::fs::remove_file(dest)?;
            std::fs::rename(tmp, dest)
        }
        r => r,
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let catalog = Catalog::from_texts(&[MANIFEST])?;
    let (path, bytes) = find_rom(args.rom, &catalog)?;
    let header = rc_gb::Header::parse(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    match catalog.identify(&bytes) {
        Some(hit) => {
            let problems = header.problems(&bytes);
            if !problems.is_empty() {
                return Err(format!("{}: {}", path.display(), problems.join("; ")));
            }
            eprintln!("warioland3: {} ({})", hit.rom.name, path.display());
        }
        None if args.any_rom => {
            eprintln!(
                "warioland3: {} ({}), not pinned",
                header.title,
                path.display()
            );
        }
        None => {
            return Err(format!(
                "{}: not the Wario Land 3 dump this program runs (docs/TARGETS.md)",
                path.display()
            ))
        }
    }
    if args.check {
        return Ok(());
    }

    // Lifted code is only valid for the pinned dump: a package's native code (RC_CODE, or
    // data/code-<target>.bin beside the program), else the Rust built in.
    if catalog.identify(&bytes).is_some() {
        if let Some(loaded) = native_in_program() {
            eprintln!("warioland3: native code in the program");
            rc_runtime::lifted::register_native(loaded);
        } else {
            match native_code() {
                Some((path, blob)) => match rc_runtime::native::load(&blob) {
                    Ok(loaded) => {
                        eprintln!("warioland3: native code {}", path.display());
                        rc_runtime::lifted::register_native(loaded);
                    }
                    Err(e) => eprintln!("warioland3: {}: {e}; running without it", path.display()),
                },
                None => register_lifted(),
            }
        }
    }
    // The settings file in the user directory (headless runs leave it alone and take the
    // defaults), then the command line over it.
    let mut settings = if args.headless {
        rc_platform::Settings::default()
    } else {
        rc_platform::Settings::load(&rc_platform::user_dir())
    };
    if let Some(s) = args.scale {
        settings.scale = s;
    }
    settings.fullscreen |= args.fullscreen;
    settings.integer_scale |= args.integer_scale;
    let colors = match settings.colors.as_str() {
        "lcd" => rc_runtime::hw::color::Colors::Lcd,
        _ => rc_runtime::hw::color::Colors::Raw,
    };
    let user = rc_platform::user_dir();
    let pack_dir = (!settings.pack.is_empty())
        .then(|| user.join("packs").join(&settings.pack))
        .filter(|p| {
            let ok = p.is_dir();
            if !ok {
                eprintln!("warioland3: pack {} not found", p.display());
            }
            ok
        });
    // Headless runs record the tiles only for RC_VIEWHASH (which hashes the view's tile layer)
    // or RC_TILE_LAYER (to time them).
    let tile_layer = (settings.tile_mode() != rc_platform::tiles::Mode::Off && !args.headless)
        || (args.headless
            && (std::env::var_os("RC_VIEWHASH").is_some()
                || std::env::var_os("RC_TILE_LAYER").is_some()));
    let options = Options {
        settings,
        pack_dir,
        dump_dir: Some(user.join("dump")),
        // The menu saves there (headless runs never write the file).
        settings_dir: (!args.headless).then(|| user.clone()),
        level_names: names::level_names(&bytes),
        music_map: MUSIC_MAP,
        soundfont: SOUNDFONT,
        ..Options::default()
    };
    let host = rc_platform::open(&options, args.headless)?;
    // Headless runs keep the player's save untouched unless RC_USER_DIR says where to write.
    let battery: Box<dyn rc_runtime::Battery> =
        if args.headless && std::env::var_os("RC_USER_DIR").is_none() {
            Box::new(rc_runtime::NoBattery)
        } else {
            Box::new(SaveFile::open(&rc_platform::user_dir())?)
        };
    let mut machine = rc_runtime::Machine::new(&bytes, header.ram_size, host, battery);
    machine.bus.ppu.set_colors(colors);
    machine.bus.ppu.set_tile_layer(tile_layer);
    machine.surroundings = Some(Box::new(wide::Levels::default()));
    // RC_MUSIC_LOG=raw: the sound unit's register writes too (docs/DEVELOPMENT.md).
    if std::env::var("RC_MUSIC_LOG").is_ok_and(|v| v == "raw") {
        machine.apu_log = true;
        machine.bus.apu.set_tap(true);
    }
    let trace = std::env::var("RC_TRACE").unwrap_or_default();
    let trace: Vec<&str> = trace.split(',').collect();
    if trace.contains(&"pc") {
        // RC_TRACE_FROM=N: count only from frame N on.
        if let Some(from) = std::env::var("RC_TRACE_FROM")
            .ok()
            .and_then(|n| n.parse().ok())
        {
            machine.run_interpreted_for(from);
        }
        machine.pc_counts = Some(Default::default());
    }
    if trace.contains(&"code") {
        machine.trace = Some(Default::default());
    }
    let record = std::env::var_os("RC_RECORD").map(PathBuf::from);
    if record.is_some() {
        machine.inputs = Some(Vec::new());
    }
    let framehash = std::env::var_os("RC_FRAMEHASH").map(PathBuf::from);
    if framehash.is_some() {
        machine.frame_hashes = Some(Vec::new());
    }
    if std::env::var_os("RC_PROFILE").is_some() {
        machine.bus.profile = Some(Default::default());
    }
    let started = std::time::Instant::now();
    // RC_WATCH=c0a0,d548,...@N: print these bytes every N frames (default 60), for debugging.
    let watch = std::env::var("RC_WATCH").ok().map(|w| {
        let (list, every) = w.split_once('@').unwrap_or((&w, "60"));
        let addrs: Vec<u16> = list
            .split(',')
            .filter_map(|a| u16::from_str_radix(a.trim(), 16).ok())
            .collect();
        (addrs, every.parse::<u64>().unwrap_or(60).max(1))
    });
    let limit = if args.frames != 0 {
        args.frames
    } else {
        u64::MAX
    };
    // The lifted program when it is built in, else the interpreter; RC_MODE=interp|lifted forces
    // one (lifted without lifted code: the dispatcher on the interpreter alone, for testing).
    let lifted = match std::env::var("RC_MODE").as_deref() {
        Ok("interp") => false,
        Ok("lifted") => true,
        _ => {
            rc_runtime::lifted::available()
                && machine.trace.is_none()
                && machine.pc_counts.is_none()
        }
    };
    eprintln!(
        "warioland3: running {}",
        if lifted {
            "the lifted code"
        } else {
            "the interpreter"
        }
    );
    let run = |m: &mut rc_runtime::Machine, n: u64| {
        if lifted {
            m.run_lifted_for(n)
        } else {
            m.run_interpreted_for(n)
        }
    };
    match &watch {
        None => loop {
            let left = limit - machine.frames.min(limit);
            run(&mut machine, left);
            // The developer menu's way into a level, then on.
            let Some(t) = machine.teleport.take() else {
                break;
            };
            if machine.quit {
                break;
            }
            teleport(&mut machine, t, &run);
            machine.bus.ppu.set_colors(colors);
            machine.bus.ppu.set_tile_layer(tile_layer);
        },
        Some((addrs, every)) => {
            while !machine.quit && machine.frames < limit {
                let n = (*every).min(limit - machine.frames);
                run(&mut machine, n);
                let vals: Vec<String> = addrs
                    .iter()
                    .map(|&a| format!("{a:04x}={:02x}", machine.bus.peek(a)))
                    .collect();
                eprintln!("frame {:6}: {}", machine.frames, vals.join(" "));
            }
        }
    }
    if machine.bus.sram_dirty {
        machine.save();
    }
    if let Some(t) = &machine.trace {
        let out = std::env::var_os("RC_TRACE_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from("traces").join(format!("run-{}.txt", std::process::id()))
            });
        if let Some(dir) = out.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let header = format!("warioland3 trace, {} frames", machine.frames);
        std::fs::write(&out, t.to_text(&header)).map_err(|e| format!("{}: {e}", out.display()))?;
        eprintln!(
            "RC_TRACE=code: {} instructions, {} entries, {} jp hl sources, {} odd returns -> {}",
            t.executed.len(),
            t.entries.len(),
            t.indirect.len(),
            t.odd_returns.len(),
            out.display()
        );
    }
    if let (Some(path), Some(inputs)) = (&record, &machine.inputs) {
        let text = format!("{}\n", rc_runtime::input_script(inputs));
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        eprintln!(
            "RC_RECORD: {} frames of input -> {}",
            inputs.len(),
            path.display()
        );
    }
    if let (Some(path), Some(hashes)) = (&framehash, &machine.frame_hashes) {
        let text: String = hashes.iter().map(|h| format!("{h:016x}\n")).collect();
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    if let Some(p) = &machine.bus.profile {
        let total = started.elapsed();
        let f = machine.frames.max(1) as f64;
        let us = |d: std::time::Duration| d.as_secs_f64() * 1e6 / f;
        let rest = total.saturating_sub(p.ppu + p.apu + p.host);
        eprintln!(
            "RC_PROFILE: per frame {:.1} us: PPU {:.1}, APU {:.1}, host {:.1}, the rest (game code, runtime) {:.1}; {:.0} catch-ups a frame",
            us(total),
            us(p.ppu),
            us(p.apu),
            us(p.host),
            us(rest),
            p.catch_ups as f64 / f
        );
    }
    if machine.entries > 0 && args.headless {
        eprintln!(
            "warioland3: the dispatcher entered compiled code {:.0} times a frame",
            machine.entries as f64 / machine.frames.max(1) as f64
        );
    }
    if !machine.misses.is_empty() {
        let total: u64 = machine.misses.values().sum();
        let rom: u64 = machine
            .misses
            .iter()
            .filter(|(l, _)| l.1 < 0x8000)
            .map(|(_, n)| n)
            .sum();
        eprintln!(
            "warioland3: {total} instructions interpreted ({rom} of them in ROM, at {} places)",
            machine.misses.keys().filter(|l| l.1 < 0x8000).count()
        );
        if std::env::var("RC_TRACE").is_ok_and(|t| t.split(',').any(|x| x == "misses")) {
            for ((b, a), n) in machine.misses.iter().filter(|(l, _)| l.1 < 0x8000).take(50) {
                eprintln!("  miss {b:02x}:{a:04x} {n}");
            }
            // Code in RAM, the busiest first (candidates for native stand-ins).
            let mut ram: Vec<_> = machine
                .misses
                .iter()
                .filter(|(l, _)| l.1 >= 0x8000)
                .collect();
            ram.sort_by(|x, y| y.1.cmp(x.1));
            for ((_, a), n) in ram.into_iter().take(40) {
                eprintln!("  ram {a:04x} {n}");
            }
        }
    }
    if machine.pc_counts.is_some() {
        eprintln!("RC_TRACE=pc: the most executed instructions (bank:address count)");
        for ((bank, pc), n) in machine.hottest(
            std::env::var("RC_TRACE_TOP")
                .ok()
                .and_then(|n| n.parse().ok())
                .unwrap_or(40),
        ) {
            eprintln!("  {bank:02x}:{pc:04x} {n}");
        }
    }
    if args.headless {
        let secs = started.elapsed().as_secs_f64();
        eprintln!(
            "warioland3: {} frames in {secs:.2} s ({:.0} frames a second)",
            machine.frames,
            machine.frames as f64 / secs
        );
    }
    Ok(())
}

/// Runs the program with its command line; the exit code.
pub fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("warioland3: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The Switch: libnx's start calls `main` of the program linked from this library
/// (`tools/build-switch`).
#[cfg(target_os = "horizon")]
#[export_name = "main"]
pub extern "C" fn switch_main(
    _argc: std::ffi::c_int,
    _argv: *mut *mut std::ffi::c_char,
) -> std::ffi::c_int {
    rc_platform::horizon::start();
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("warioland3: {e}");
            1
        }
    }
}

/// Android: SDL's `SDLActivity` loads `libmain.so` and calls this on its own thread.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn SDL_main(
    _argc: std::ffi::c_int,
    _argv: *mut *mut std::ffi::c_char,
) -> std::ffi::c_int {
    match run() {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("warioland3: {e}");
            1
        }
    }
}
