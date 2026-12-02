// SPDX-License-Identifier: MIT
//! `recomp`: the recompiler command line.
//!
//! Commands: `identify`, `info`, `discover`, `disasm`. Planned (docs/PLAN.md): `lift` (M3),
//! `convert` and `template` (M7).

use rc_gb::{CgbMode, Header};
use rc_manifest::Catalog;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
recomp - static recompiler for Wario Land 3 (Game Boy Color)

USAGE:
    recomp identify [--games DIR] FILE...   match cartridge images against the manifests
                                            by size and SHA-256
    recomp info [--games DIR] FILE          show the cartridge header and the manifest match
    recomp discover [--games DIR] [--trace FILE]... [--out FILE] [--verbose] ROM
                                            find the code: the coverage report per bank, the
                                            problems, and the code map (default:
                                            generated/<game>/codemap.json)
    recomp lift [--games DIR] [--trace FILE]... [--out DIR] ROM
                                            discover, then write the lifted Rust (default:
                                            generated/<game>/): the shards, the table, the map
    recomp disasm FILE BANK:ADDR [COUNT]    disassemble COUNT instructions (default 32) for
                                            looking at the code here; never paste the output
                                            anywhere public (CONTRIBUTING.md)
    recomp help

--games DIR is the folder of the manifests (default: games/ of this repository).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("recomp: {e}");
            ExitCode::FAILURE
        }
    }
}

fn default_games_dir() -> PathBuf {
    // The repository's games/ when run from inside it, else beside the current directory.
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../games");
    if here.is_dir() {
        here
    } else {
        PathBuf::from("games")
    }
}

/// Splits `--games DIR` off the arguments.
fn games_option(args: &[String]) -> Result<(PathBuf, Vec<&String>), String> {
    let mut games = None;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--games" {
            games = Some(PathBuf::from(it.next().ok_or("--games needs a folder")?));
        } else {
            rest.push(a);
        }
    }
    Ok((games.unwrap_or_else(default_games_dir), rest))
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let Some((cmd, rest)) = args.split_first() else {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    };
    match cmd.as_str() {
        "identify" => identify(rest),
        "info" => info(rest),
        "disasm" => disasm(rest),
        "discover" => discover(rest).map(|_| ExitCode::SUCCESS),
        "lift" => lift(rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        other => Err(format!("unknown command {other:?}\n\n{USAGE}")),
    }
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn identify(args: &[String]) -> Result<ExitCode, String> {
    let (games, files) = games_option(args)?;
    if files.is_empty() {
        return Err("identify needs at least one file".into());
    }
    let catalog = Catalog::load_dir(&games)?;
    let mut all_known = true;
    for f in files {
        let bytes = read(f)?;
        match catalog.identify(&bytes) {
            Some(hit) => println!(
                "{f}: {} / {} ({})",
                hit.game.game.id, hit.rom.id, hit.rom.name
            ),
            None => {
                all_known = false;
                println!("{f}: unknown (not a dump the manifests pin)");
            }
        }
    }
    Ok(if all_known {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn info(args: &[String]) -> Result<ExitCode, String> {
    let (games, files) = games_option(args)?;
    let [f] = files.as_slice() else {
        return Err("info takes one file".into());
    };
    let bytes = read(f)?;
    let h = Header::parse(&bytes).map_err(|e| format!("{f}: {e}"))?;
    let cgb = match h.cgb {
        CgbMode::Dmg => "Game Boy",
        CgbMode::Enhanced => "Game Boy and Color Game Boy",
        CgbMode::Only => "Color Game Boy only",
    };
    println!("file          {f}");
    println!("size          {} bytes", bytes.len());
    println!("sha256        {}", rc_manifest::sha256_hex(&bytes));
    println!("title         {}", h.title);
    println!("manufacturer  {}", h.manufacturer);
    println!("licensee      {}", h.licensee);
    println!(
        "system        {cgb}{}",
        if h.sgb { ", Super Game Boy" } else { "" }
    );
    println!("cartridge     {}", h.cart);
    println!(
        "rom           {} KiB, {} banks",
        h.rom_size / 1024,
        h.rom_banks()
    );
    println!(
        "ram           {} KiB, {} banks",
        h.ram_size / 1024,
        h.ram_banks()
    );
    println!(
        "region        {}",
        if h.overseas { "overseas" } else { "Japan" }
    );
    println!("version       {}", h.version);
    println!("entry         {:02x?}", h.entry);
    println!(
        "checksums     header 0x{:02x}, global 0x{:04x}",
        h.header_checksum, h.global_checksum
    );
    let problems = h.problems(&bytes);
    for p in &problems {
        println!("problem       {p}");
    }
    let catalog = Catalog::load_dir(&games)?;
    match catalog.identify(&bytes) {
        Some(hit) => {
            println!(
                "manifest      {} / {} ({})",
                hit.game.game.id, hit.rom.id, hit.rom.name
            );
            let r = hit.rom;
            let agrees = r.title == h.title
                && r.cart_type == h.cart.code
                && r.rom_banks == h.rom_banks()
                && r.ram_size == h.ram_size
                && r.manufacturer
                    .as_deref()
                    .is_none_or(|m| m == h.manufacturer);
            if !agrees {
                println!("problem       the header differs from what the manifest records");
                return Ok(ExitCode::FAILURE);
            }
        }
        None => println!("manifest      no match"),
    }
    Ok(if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn disasm(args: &[String]) -> Result<ExitCode, String> {
    let (file, at, count) = match args {
        [f, a] => (f, a, 32),
        [f, a, n] => (f, a, n.parse().map_err(|_| format!("{n}: not a count"))?),
        _ => return Err("disasm takes FILE BANK:ADDR [COUNT]".into()),
    };
    let bytes = read(file)?;
    let rom = rc_gb::Rom::new(&bytes).map_err(|e| e.to_string())?;
    let (bank, mut pc) = rc_manifest::parse_bank_addr(at)?;
    if pc >= 0x8000 {
        return Err("only ROM can be disassembled".into());
    }
    for _ in 0..count {
        let window: Vec<u8> = (0..3)
            .map(|i| pc.wrapping_add(i))
            .map(|a| {
                if a < 0x8000 {
                    rom.byte(usize::from(bank), a)
                } else {
                    0
                }
            })
            .collect();
        let insn = rc_sm83::decode(pc, &window);
        let hex: Vec<String> = window[..usize::from(insn.len)]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let shown_bank = if pc < 0x4000 { 0 } else { bank };
        println!(
            "{shown_bank:02x}:{pc:04x}  {:<9} {}",
            hex.join(" "),
            insn.op
        );
        pc = pc.wrapping_add(u16::from(insn.len));
        if pc >= 0x8000 {
            break;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// What `discover` found, for `lift`.
struct Discovered {
    map: rc_discover::CodeMap,
    hints: rc_discover::Hints,
    game: String,
    out_dir: PathBuf,
    rom_sha256: String,
    traces: Vec<String>,
}

fn discover(args: &[String]) -> Result<Discovered, String> {
    let (games, rest) = games_option(args)?;
    let mut traces = rc_discover::TraceData::default();
    let mut out = None;
    let mut out_dir = None;
    let mut verbose = false;
    let mut rom_path = None;
    let mut trace_names = Vec::new();
    let mut it = rest.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--trace" => {
                let f = it.next().ok_or("--trace needs a file")?;
                let text = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
                traces.add_text(&text).map_err(|e| format!("{f}: {e}"))?;
                trace_names.push(f.clone());
            }
            "--out-dir" => {
                out_dir = Some(PathBuf::from(it.next().ok_or("--out-dir needs a folder")?))
            }
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out needs a file")?)),
            "--verbose" => verbose = true,
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ => rom_path = Some(a.clone()),
        }
    }
    let rom_path = rom_path.ok_or("discover needs the ROM")?;
    let bytes = read(&rom_path)?;
    let catalog = Catalog::load_dir(&games)?;
    let hit = catalog
        .identify(&bytes)
        .ok_or(format!("{rom_path}: not a dump the manifests pin"))?;
    let d = &hit.game.discover;
    let hints = rc_discover::Hints {
        seeds: d.seed_list()?,
        inline_tables: d.inline_table_list()?,
        data: d.data_list()?,
        bank_shadow: d.bank_shadow_addr()?,
    };
    let rom = rc_gb::Rom::new(&bytes).map_err(|e| e.to_string())?;
    let map = rc_discover::discover(&rom, &hints, &traces);
    print!("{}", map.report());
    let shown = if verbose { map.problems.len() } else { 20 };
    for p in map.problems.iter().take(shown) {
        println!("problem: {p}");
    }
    if map.problems.len() > shown {
        println!(
            "... {} more problems (--verbose)",
            map.problems.len() - shown
        );
    }
    let out_dir = out_dir.unwrap_or_else(|| PathBuf::from("generated").join(&hit.game.game.id));
    let out = out.unwrap_or_else(|| out_dir.join("codemap.json"));
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&out, map.to_json()).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("code map: {}", out.display());
    Ok(Discovered {
        map,
        hints,
        game: hit.game.game.id.clone(),
        out_dir,
        rom_sha256: hit.rom.sha256.clone(),
        traces: trace_names,
    })
}

fn games_dir_of(args: &[String]) -> Result<PathBuf, String> {
    Ok(games_option(args)?.0)
}

/// Writes `contents` to `path` unless it holds that already (so cargo rebuilds only what changed).
fn write_if_changed(path: &Path, contents: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == contents) {
        return Ok(false);
    }
    std::fs::write(path, contents).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

fn lift(args: &[String]) -> Result<ExitCode, String> {
    // `--out DIR` for lift is the folder; discover's own --out is the map file.
    let args: Vec<String> = args
        .iter()
        .map(|a| {
            if a == "--out" {
                "--out-dir".to_string()
            } else {
                a.clone()
            }
        })
        .collect();
    let d = discover(&args)?;
    let header = format!(
        "{} (ROM sha256 {}), traces: {}",
        d.game,
        &d.rom_sha256[..16],
        if d.traces.is_empty() {
            "none".to_string()
        } else {
            d.traces.join(", ")
        }
    );
    let out = rc_emit_rust::emit(&d.map, &d.hints.inline_tables, &header);
    let mut changed = 0;
    // What the lift used, so a build notices a manifest changed since (games/<id>/build.rs).
    let manifest = std::fs::read(games_dir_of(&args)?.join(&d.game).join("game.toml"))
        .map_err(|e| format!("game.toml: {e}"))?;
    write_if_changed(
        &d.out_dir.join("lift-inputs.txt"),
        &format!("game.toml {}\n", rc_manifest::sha256_hex(&manifest)),
    )?;
    for (name, text) in &out.files {
        if write_if_changed(&d.out_dir.join(name), text)? {
            changed += 1;
        }
    }
    println!(
        "lifted: {} functions, {} blocks, {} instructions; {} of {} files changed in {}",
        out.functions,
        out.blocks,
        out.instructions,
        changed,
        out.files.len(),
        d.out_dir.display()
    );
    Ok(ExitCode::SUCCESS)
}
