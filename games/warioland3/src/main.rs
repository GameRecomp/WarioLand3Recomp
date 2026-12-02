// SPDX-License-Identifier: MIT
//! `warioland3`: finds the player's cartridge image, checks it against the manifest and runs it.
//!
//! Until the runtime exists (docs/PLAN.md, M1) the program opens the window and shows a test
//! picture, so the platform layer can be tried on every system.

use rc_manifest::Catalog;
use rc_platform::{Options, Picture, SCREEN_H, SCREEN_W};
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
    --check           identify the ROM and stop";

struct Args {
    rom: Option<PathBuf>,
    headless: bool,
    frames: u64,
    check: bool,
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

/// Until the runtime runs the game: vertical bars in the Color Game Boy's colours, moving.
fn test_picture(picture: &mut Picture, frame: u64) {
    const BARS: [u32; 4] = [0xe0f8d0, 0x88c070, 0x346856, 0x081820];
    for y in 0..SCREEN_H {
        for x in 0..SCREEN_W {
            let bar = (x + frame as usize) / 40 % 4;
            picture[y * SCREEN_W + x] = BARS[bar];
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let catalog = Catalog::from_texts(&[MANIFEST])?;
    let (path, bytes) = find_rom(args.rom, &catalog)?;
    let hit = catalog.identify(&bytes).ok_or(format!(
        "{}: not the Wario Land 3 dump this program runs (docs/TARGETS.md)",
        path.display()
    ))?;
    let header = rc_gb::Header::parse(&bytes).map_err(|e| e.to_string())?;
    let problems = header.problems(&bytes);
    if !problems.is_empty() {
        return Err(format!("{}: {}", path.display(), problems.join("; ")));
    }
    eprintln!("warioland3: {} ({})", hit.rom.name, path.display());
    if args.check {
        return Ok(());
    }
    eprintln!("warioland3: the runtime is not written yet (docs/PLAN.md, M1): a test picture");

    let mut host = rc_platform::open(&args.options, args.headless)?;
    let mut picture: Box<Picture> = Box::new([0; SCREEN_W * SCREEN_H]);
    let mut frame = 0u64;
    loop {
        test_picture(&mut picture, frame);
        let input = host.frame(&picture);
        frame += 1;
        if input.quit || (args.frames != 0 && frame >= args.frames) {
            break;
        }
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
