// SPDX-License-Identifier: MIT
//! `recomp`: the recompiler command line.
//!
//! Commands: `identify`, `info`, `discover`, `disasm`. Planned (docs/PLAN.md): `lift` (M3),
//! `convert` and `template` (M7).

use rc_gb::{CgbMode, Header};
use rc_manifest::Catalog;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod licenses;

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
    recomp native [--games DIR] [--target NAME] [-o FILE] ROM
                                            discover (from the manifest's seeds) and compile
                                            the code with Cranelift into a blob (default: this
                                            machine's target, generated/<game>/code-<target>.bin)
    recomp template --system SYSTEM --shell FILE [--appimage-runtime FILE --icon SVG] -o FILE
                                            a shell template: the program built without lifted
                                            code, for a system, with LICENSES.txt (CI makes these;
                                            run in the repository)
    recomp licenses [PACKAGE...] [-o FILE]  the licences of what the packages (default:
                                            warioland3) are made of, from cargo metadata
    recomp convert [--games DIR] --system SYSTEM [--templates DIR | --template FILE] [-o FILE] ROM
                                            the game for SYSTEM from your dump: native code
                                            (Cranelift) into the shell template, as a zip,
                                            AppImage, .exe, APK, IPA or .nro (default: out/)
    recomp wasm [--games DIR] [-o FILE] ROM  the code as a WebAssembly module for the browser
                                            player (as the converter page makes it; default:
                                            generated/<game>/code.wasm)
    recomp seeds [--games DIR] --trace FILE... ROM
                                            write the traces' entries into the game's seeds
                                            file (addresses only), for discovery without traces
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

/// The manifests in `games` when it exists (development), else the ones built into the
/// converter (a converter runs without the repository).
fn load_catalog(games: &Path) -> Result<Catalog, String> {
    if games.is_dir() {
        return Catalog::load_dir(games);
    }
    rc_convert::code::catalog()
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
        "seeds" => seeds(rest),
        "native" => native(rest),
        "template" => template(rest),
        "licenses" => licenses_command(rest),
        "wasm" => wasm(rest),
        "convert" => convert(rest),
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
    let catalog = load_catalog(&games)?;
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
    let catalog = load_catalog(&games)?;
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
    let catalog = load_catalog(&games)?;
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

fn seeds(args: &[String]) -> Result<ExitCode, String> {
    let (games, rest) = games_option(args)?;
    let mut traces = rc_discover::TraceData::default();
    let mut rom_path = None;
    let mut it = rest.into_iter();
    while let Some(a) = it.next() {
        if a == "--trace" {
            let f = it.next().ok_or("--trace needs a file")?;
            let text = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
            traces.add_text(&text).map_err(|e| format!("{f}: {e}"))?;
        } else {
            rom_path = Some(a.clone());
        }
    }
    let rom_path = rom_path.ok_or("seeds needs the ROM")?;
    let bytes = read(&rom_path)?;
    let catalog = load_catalog(&games)?;
    let hit = catalog
        .identify(&bytes)
        .ok_or(format!("{rom_path}: not a dump the manifests pin"))?;
    let file = hit
        .game
        .discover
        .seeds_file
        .clone()
        .ok_or("the manifest names no seeds_file")?;
    let mut all: std::collections::BTreeSet<(u16, u16)> =
        hit.game.discover.seed_list()?.into_iter().collect();
    let before = all.len();
    all.extend(traces.entries.iter().copied());
    all.extend(traces.indirect.iter().map(|&(_, t)| t));
    all.extend(traces.odd_returns.iter().map(|&(_, t)| t));
    all.retain(|&(_, a)| a < 0x8000);
    // Executed code that discovery from the seeds alone does not reach (a block only entered
    // after an interrupt, say) becomes a seed too, until nothing executed is missing.
    let rom = rc_gb::Rom::new(&bytes).map_err(|e| e.to_string())?;
    let d = &hit.game.discover;
    for _ in 0..8 {
        let hints = rc_discover::Hints {
            seeds: all.iter().copied().collect(),
            inline_tables: d.inline_table_list()?,
            data: d.data_list()?,
            bank_shadow: d.bank_shadow_addr()?,
        };
        let map = rc_discover::discover(&rom, &hints, &rc_discover::TraceData::default());
        let missing: Vec<(u16, u16)> = traces
            .executed
            .iter()
            .copied()
            .filter(|l| l.1 < 0x8000 && !map.code.contains_key(l))
            .collect();
        if missing.is_empty() {
            break;
        }
        // The first instruction of each missing stretch is enough.
        for l in &missing {
            let prev_missing = missing
                .iter()
                .any(|m| m.0 == l.0 && m.1 < l.1 && l.1 - m.1 <= 3);
            if !prev_missing {
                all.insert(*l);
            }
        }
    }
    let path = games.join(&hit.game.game.id).join(&file);
    let mut text = String::from(
        "# Entries the run traces saw: bank:address, nothing else (recomp seeds writes this).\n",
    );
    for (b, a) in &all {
        text.push_str(&format!("{b:02x}:{a:04x}\n"));
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "{} seeds ({} new) in {}",
        all.len(),
        all.len() - before,
        path.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// The code blob for `target`, from the dump alone (the manifest's seeds, no traces).
fn native_blob(
    catalog: &Catalog,
    bytes: &[u8],
    target: rc_emit_native::Target,
) -> Result<Vec<u8>, String> {
    rc_convert::code::native(catalog, bytes, target)
}

fn native(args: &[String]) -> Result<ExitCode, String> {
    let (games, rest) = games_option(args)?;
    let mut target = rc_emit_native::Target::host();
    let mut out = None;
    let mut rom_path = None;
    let mut it = rest.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--target" => {
                let n = it.next().ok_or("--target needs a name")?;
                target = Some(
                    rc_emit_native::Target::from_name(n).ok_or(format!("unknown target {n}"))?,
                );
            }
            "-o" => out = Some(PathBuf::from(it.next().ok_or("-o needs a file")?)),
            _ => rom_path = Some(a.clone()),
        }
    }
    let target = target.ok_or("no target for this machine: name one with --target")?;
    let rom_path = rom_path.ok_or("native needs the ROM")?;
    let bytes = read(&rom_path)?;
    let catalog = load_catalog(&games)?;
    let started = std::time::Instant::now();
    let blob = native_blob(&catalog, &bytes, target)?;
    let id = &catalog.identify(&bytes).unwrap().game.game.id;
    let out = out.unwrap_or_else(|| {
        PathBuf::from("generated")
            .join(id)
            .join(format!("code-{}.bin", target.name()))
    });
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&out, &blob).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "{}: {} KiB of {} code in {:.1} s",
        out.display(),
        blob.len() / 1024,
        target.name(),
        started.elapsed().as_secs_f64()
    );
    Ok(ExitCode::SUCCESS)
}

fn option_value<'a>(
    it: &mut impl Iterator<Item = &'a String>,
    name: &str,
) -> Result<&'a String, String> {
    it.next().ok_or(format!("{name} needs a value"))
}

fn template(args: &[String]) -> Result<ExitCode, String> {
    let (mut system, mut shell, mut runtime, mut icon, mut out) = (None, None, None, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--system" => system = Some(option_value(&mut it, a)?.clone()),
            "--shell" => shell = Some(option_value(&mut it, a)?.clone()),
            "--appimage-runtime" => runtime = Some(option_value(&mut it, a)?.clone()),
            "--icon" => icon = Some(option_value(&mut it, a)?.clone()),
            "-o" => out = Some(option_value(&mut it, a)?.clone()),
            s => return Err(format!("unknown argument {s}")),
        }
    }
    let system = system.ok_or("template needs --system")?;
    let shell_path = shell.ok_or("template needs --shell")?;
    let out = out.ok_or("template needs -o")?;
    let shell = read(&shell_path)?;
    let shell_name = Path::new(&shell_path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "warioland3".into());
    let rt;
    let svg;
    let appimage = match runtime {
        Some(r) => {
            rt = read(&r)?;
            svg = read(icon.as_deref().ok_or("an AppImage template needs --icon")?)?;
            Some(rc_convert::AppImageParts {
                runtime: &rt,
                icon_svg: &svg,
            })
        }
        None => None,
    };
    // The licences of what the shell is made of go with it (run in the repository); the Switch's
    // program also holds its system libraries.
    let mut licenses = licenses::text(&["warioland3"])?;
    if system == "switch" {
        licenses.push_str(&licenses::switch());
    }
    let bytes = rc_convert::make_template(
        &system,
        &shell_name,
        &shell,
        appimage,
        &[],
        licenses.as_bytes(),
    )?;
    std::fs::write(&out, &bytes).map_err(|e| format!("{out}: {e}"))?;
    println!("{out}: template for {system}, {} KiB", bytes.len() / 1024);
    Ok(ExitCode::SUCCESS)
}

fn licenses_command(args: &[String]) -> Result<ExitCode, String> {
    let (mut packages, mut out) = (Vec::new(), None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = Some(option_value(&mut it, a)?.clone()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            p => packages.push(p.to_string()),
        }
    }
    if packages.is_empty() {
        packages.push("warioland3".into());
    }
    let roots: Vec<&str> = packages.iter().map(String::as_str).collect();
    let text = licenses::text(&roots)?;
    match out {
        Some(o) => {
            std::fs::write(&o, &text).map_err(|e| format!("{o}: {e}"))?;
            println!(
                "{o}: the licences of {}, {} KiB",
                roots.join(", "),
                text.len() / 1024
            );
        }
        None => print!("{text}"),
    }
    Ok(ExitCode::SUCCESS)
}

fn convert(args: &[String]) -> Result<ExitCode, String> {
    let (games, rest) = games_option(args)?;
    let (mut system, mut templates, mut tpl_file, mut out, mut rom_path) =
        (None, None, None, None, None);
    let mut it = rest.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--system" => system = Some(it.next().ok_or("--system needs a name")?.clone()),
            "--templates" => {
                templates = Some(PathBuf::from(
                    it.next().ok_or("--templates needs a folder")?,
                ))
            }
            "--template" => {
                tpl_file = Some(PathBuf::from(it.next().ok_or("--template needs a file")?))
            }
            "-o" => out = Some(PathBuf::from(it.next().ok_or("-o needs a file")?)),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ => rom_path = Some(a.clone()),
        }
    }
    let system = system.ok_or("convert needs --system")?;
    if rc_convert::default_targets(&system).is_some() && !rc_convert::enabled(&system) {
        return Err(format!("{system}: switched off (platforms.json)"));
    }
    let rom_path = rom_path.ok_or("convert needs your dump")?;
    let bytes = read(&rom_path)?;
    let catalog = load_catalog(&games)?;
    catalog.identify(&bytes).ok_or(format!(
        "{rom_path}: not the dump this converter knows (docs/TARGETS.md)"
    ))?;
    let tpl_path = match (tpl_file, templates) {
        (Some(f), _) => f,
        (None, Some(d)) => d.join(format!("template-{system}.zip")),
        (None, None) => PathBuf::from("templates").join(format!("template-{system}.zip")),
    };
    let tpl_bytes = std::fs::read(&tpl_path).map_err(|e| format!("{}: {e}", tpl_path.display()))?;
    let tpl = rc_convert::template(&tpl_bytes)?;
    let started = std::time::Instant::now();
    let mut blobs = Vec::new();
    for &t in &tpl.targets {
        blobs.push((t, native_blob(&catalog, &bytes, t)?));
    }
    let pkg = rc_convert::package(&tpl, &blobs, &bytes)?;
    let ext = if tpl.apk {
        "apk"
    } else if tpl.nro {
        "nro"
    } else if tpl.ios {
        "ipa"
    } else if tpl.appimage {
        "AppImage"
    } else if tpl.exe {
        "exe"
    } else {
        "zip"
    };
    let out =
        out.unwrap_or_else(|| PathBuf::from("out").join(format!("WarioLand3-{system}.{ext}")));
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&out, &pkg).map_err(|e| format!("{}: {e}", out.display()))?;
    #[cfg(unix)]
    if tpl.appimage {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755));
    }
    println!(
        "{}: {:.1} MB in {:.1} s",
        out.display(),
        pkg.len() as f64 / 1e6,
        started.elapsed().as_secs_f64()
    );
    Ok(ExitCode::SUCCESS)
}

fn wasm(args: &[String]) -> Result<ExitCode, String> {
    let (games, rest) = games_option(args)?;
    let (mut out, mut rom_path) = (None, None);
    let mut it = rest.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = Some(PathBuf::from(it.next().ok_or("-o needs a file")?)),
            _ => rom_path = Some(a.clone()),
        }
    }
    let rom_path = rom_path.ok_or("wasm needs the ROM")?;
    let bytes = read(&rom_path)?;
    let catalog = load_catalog(&games)?;
    let hit = catalog
        .identify(&bytes)
        .ok_or("not a dump the manifests pin")?;
    let d = &hit.game.discover;
    let hints = rc_discover::Hints {
        seeds: d.seed_list()?,
        inline_tables: d.inline_table_list()?,
        data: d.data_list()?,
        bank_shadow: d.bank_shadow_addr()?,
    };
    let rom = rc_gb::Rom::new(&bytes).map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    let map = rc_discover::discover(&rom, &hints, &rc_discover::TraceData::default());
    let o = rc_emit_wasm::compile(&rom, &map, &hints.inline_tables);
    let out = out.unwrap_or_else(|| {
        PathBuf::from("generated")
            .join(&hit.game.game.id)
            .join("code.wasm")
    });
    std::fs::write(&out, &o.module).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "{}: {} KiB, {} entries, in {:.1} s",
        out.display(),
        o.module.len() / 1024,
        o.entries.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(ExitCode::SUCCESS)
}
