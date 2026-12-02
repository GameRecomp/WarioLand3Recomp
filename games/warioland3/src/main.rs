// SPDX-License-Identifier: MIT
//! `warioland3`: finds the player's cartridge image, checks it against the manifest and runs it.
//!
//! Until the lifted code exists (docs/PLAN.md, M3) the runtime's interpreter runs the game.

use rc_manifest::Catalog;
use rc_platform::Options;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const MANIFEST: &str = include_str!("../game.toml");

const USAGE: &str = "\
warioland3 - Wario Land 3, recompiled

USAGE:
    warioland3 [OPTIONS] [ROM]

ROM is your cartridge image (.gbc); without it the program looks at $RC_ROM, then in orig/
and data/ beside the program.

OPTIONS:
    --headless        no window (scripted runs)
    --frames N        stop after N frames
    --scale N         window size as a multiple of 160x144 (default 4)
    --fullscreen      start in full screen (Alt+Enter or F11 switch)
    --integer-scale   whole multiples only
    --check           identify the ROM and stop
    --any-rom         run a cartridge the manifest does not pin (test ROMs; development)";

struct Args {
    rom: Option<PathBuf>,
    headless: bool,
    frames: u64,
    check: bool,
    any_rom: bool,
    options: Options,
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
        options: Options::default(),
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
            "--scale" => a.options.scale = number("--scale")? as u32,
            "--fullscreen" => a.options.fullscreen = true,
            "--integer-scale" => a.options.integer_scale = true,
            "--check" => a.check = true,
            "--any-rom" => a.any_rom = true,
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

/// The cartridge image: the argument, `$RC_ROM`, or the first file the manifest knows in
/// `orig/` or in `data/` beside the program.
fn find_rom(arg: Option<PathBuf>, catalog: &Catalog) -> Result<(PathBuf, Vec<u8>), String> {
    if let Some(p) = arg.or_else(|| std::env::var_os("RC_ROM").map(PathBuf::from)) {
        let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        return Ok((p, bytes));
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

/// Cartridge RAM in `<user dir>/WarioLand3.sav`: 32 KiB, the raw format other programs read too.
struct SaveFile(PathBuf);

impl rc_runtime::Battery for SaveFile {
    fn load(&mut self) -> Option<Vec<u8>> {
        std::fs::read(&self.0).ok()
    }

    fn save(&mut self, data: &[u8]) {
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // Written beside and renamed, so a crash never leaves half a save.
        let tmp = self.0.with_extension("sav.tmp");
        let ok = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, &self.0));
        if let Err(e) = ok {
            eprintln!("warioland3: {}: {e}", self.0.display());
        }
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

    let host = rc_platform::open(&args.options, args.headless)?;
    // Headless runs keep the player's save untouched unless RC_USER_DIR says where to write.
    let battery: Box<dyn rc_runtime::Battery> =
        if args.headless && std::env::var_os("RC_USER_DIR").is_none() {
            Box::new(rc_runtime::NoBattery)
        } else {
            Box::new(SaveFile(rc_platform::user_dir().join("WarioLand3.sav")))
        };
    let mut machine = rc_runtime::Machine::new(&bytes, header.ram_size, host, battery);
    let started = std::time::Instant::now();
    if args.frames != 0 {
        machine.run_interpreted_for(args.frames);
    } else {
        machine.run_interpreted();
    }
    if machine.bus.sram_dirty {
        machine.save();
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

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("warioland3: {e}");
            ExitCode::FAILURE
        }
    }
}
