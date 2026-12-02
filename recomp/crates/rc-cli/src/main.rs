// SPDX-License-Identifier: MIT
//! `recomp`: the recompiler command line.
//!
//! Commands so far: `identify`, `info`. Planned (docs/PLAN.md): `trace` (M1), `discover` (M2),
//! `lift` (M3), `convert` and `template` (M7).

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
