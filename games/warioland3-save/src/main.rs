// SPDX-License-Identifier: MIT
//! `wl3save`: shows and edits a Wario Land 3 save: the JSON the shell keeps
//! (`WarioLand3.json`) or the 32 KiB battery RAM (an emulator's `.sav`). See `wl3save help`.

use std::path::PathBuf;
use std::process::ExitCode;
use wl3save::json::{self, mems};
use wl3save::{describe, Chests, Error, Kind, Mem, Save, COLOURS, LEVELS, TREASURES};

const HELP: &str = "\
wl3save: a save editor for Wario Land 3 (the shell's JSON or 32 KiB battery RAM)

  wl3save show SAVE [--rom ROM]           everything in it
  wl3save set SAVE KEY=VALUE... (-o OUT | --in-place) [--rom ROM]
  wl3save fix SAVE (-o OUT | --in-place)  make every sum again
  wl3save sync SAVE (-o OUT | --in-place) the first valid copy over the others
  wl3save dump SAVE [progress|game]       every byte of a record, with what it holds
  wl3save diff A B                        the bytes two saves differ in
  wl3save convert SAVE OUT                as JSON (OUT ending in .json) or battery RAM

KEY=VALUE (every copy that holds the byte is changed and the sums are made again):
  coins=N               0-999
  counter=N             the save counter
  language=en|ja
  level=N               the level Wario is in (1-25)
  night=on|off          the time of day of the next level
  cleared=on|off        the game beaten (the title offers the time attack)
  treasure.N=on|off     treasure N (1-100); treasures=all|none
  chest.L.COLOUR=on|off the treasure in level L's grey, red, green or blue chest (needs --rom:
                        the table is read from your cartridge)
  time.L=M:SS|none      level L's best time; times=none
  golf.C=N|none         golf course C's best result (1-4)
  music.L=on|off        level L's mark for all eight musical coins; music=all|none
  game=none             drop the game in progress (the title then starts from the progress)
  ADDR=VALUE            any byte by the game's address: ca3b=0x01, 2:d00f=3, 1:d010=0
  sram.OFFSET=VALUE     any byte of the file (sram.0x7a0=0)

SAVE is either format. OUT is JSON when it ends in .json, else battery RAM; --in-place keeps the
format and the old file as SAVE.bak. A JSON save's \"extra\" goes along to a JSON OUT.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("wl3save: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Opts {
    files: Vec<String>,
    rom: Option<PathBuf>,
    out: Option<PathBuf>,
    in_place: bool,
}

fn opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        files: Vec::new(),
        rom: None,
        out: None,
        in_place: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--rom" => o.rom = Some(it.next().ok_or("--rom needs a file")?.into()),
            "-o" => o.out = Some(it.next().ok_or("-o needs a file")?.into()),
            "--in-place" => o.in_place = true,
            _ => o.files.push(a.clone()),
        }
    }
    Ok(o)
}

fn read(path: &str) -> Result<(Save, Option<json::Extra>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    if json::is_json(&bytes) {
        let text = String::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?;
        let (s, extra) = json::from_json(&text).map_err(|e| format!("{path}: {e}"))?;
        return Ok((s, Some(extra)));
    }
    Ok((Save::new(bytes).map_err(|e| format!("{path}: {e}"))?, None))
}

fn load(path: &str) -> Result<Save, String> {
    Ok(read(path)?.0)
}

fn chests(rom: &Option<PathBuf>) -> Result<Option<Chests>, String> {
    let Some(p) = rom else { return Ok(None) };
    let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Chests::from_rom(&bytes)
        .map(Some)
        .ok_or_else(|| format!("{}: not Wario Land 3", p.display()))
}

fn store(save: &Save, src: &str, o: &Opts) -> Result<(), String> {
    let dst: PathBuf = match (&o.out, o.in_place) {
        (Some(p), _) => p.clone(),
        (None, true) => {
            let bak = format!("{src}.bak");
            std::fs::copy(src, &bak).map_err(|e| format!("{bak}: {e}"))?;
            PathBuf::from(src)
        }
        (None, false) => return Err("say where to write: -o OUT or --in-place".into()),
    };
    let as_json = match (&o.out, o.in_place) {
        (Some(p), _) => p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
        _ => read(src)?.1.is_some(),
    };
    let data = if as_json {
        let extra = read(src).ok().and_then(|(_, e)| e).unwrap_or_default();
        json::to_json(save, &extra).into_bytes()
    } else {
        save.bytes.clone()
    };
    std::fs::write(&dst, data).map_err(|e| format!("{}: {e}", dst.display()))?;
    eprintln!("wl3save: wrote {}", dst.display());
    Ok(())
}

fn run(args: &[String]) -> Result<(), String> {
    let Some((cmd, rest)) = args.split_first() else {
        print!("{HELP}");
        return Ok(());
    };
    let o = opts(rest)?;
    match cmd.as_str() {
        "show" => {
            let [f] = &o.files[..] else {
                return Err("show takes SAVE".into());
            };
            print!("{}", show(&load(f)?, chests(&o.rom)?.as_ref()));
            Ok(())
        }
        "set" => {
            let (f, edits) = o.files.split_first().ok_or("set takes SAVE KEY=VALUE...")?;
            if edits.is_empty() {
                return Err("set: nothing to set".into());
            }
            let mut s = load(f)?;
            let c = chests(&o.rom)?;
            for e in edits {
                apply(&mut s, e, c.as_ref()).map_err(|m| format!("{e}: {m}"))?;
            }
            store(&s, f, &o)
        }
        "fix" | "sync" => {
            let [f] = &o.files[..] else {
                return Err(format!("{cmd} takes SAVE"));
            };
            let mut s = load(f)?;
            if cmd == "fix" {
                s.fix();
            } else {
                s.sync();
            }
            store(&s, f, &o)
        }
        "dump" => {
            let (f, kind) = match &o.files[..] {
                [f] => (f, Kind::Progress),
                [f, k] if k == "progress" => (f, Kind::Progress),
                [f, k] if k == "game" => (f, Kind::Game),
                _ => return Err("dump takes SAVE [progress|game]".into()),
            };
            print!("{}", dump(&load(f)?, kind));
            Ok(())
        }
        "diff" => {
            let [a, b] = &o.files[..] else {
                return Err("diff takes A B".into());
            };
            print!("{}", diff(&load(a)?, &load(b)?));
            Ok(())
        }
        "convert" => {
            let [f, out] = &o.files[..] else {
                return Err("convert takes SAVE OUT".into());
            };
            let to = Opts {
                files: Vec::new(),
                rom: None,
                out: Some(out.into()),
                in_place: false,
            };
            store(&load(f)?, f, &to)
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        _ => Err(format!("{cmd}: no such command (wl3save help)")),
    }
}

fn on_off(v: &str) -> Result<bool, String> {
    match v {
        "on" | "1" | "yes" | "true" => Ok(true),
        "off" | "0" | "no" | "false" => Ok(false),
        _ => Err(format!("{v}: on or off")),
    }
}

fn number(v: &str) -> Result<u32, String> {
    let r = match v.strip_prefix("0x") {
        Some(h) => u32::from_str_radix(h, 16),
        None => v.parse(),
    };
    r.map_err(|_| format!("{v}: not a number"))
}

fn byte(v: &str) -> Result<u8, String> {
    u8::try_from(number(v)?).map_err(|_| format!("{v}: not a byte"))
}

fn index(s: &str, what: &str) -> Result<usize, String> {
    s.parse().map_err(|_| format!("{s}: not a {what}"))
}

fn apply(s: &mut Save, edit: &str, chests: Option<&Chests>) -> Result<(), String> {
    let (key, v) = edit.split_once('=').ok_or("KEY=VALUE")?;
    let e = |r: Result<(), Error>| r.map_err(|e| e.to_string());
    let parts: Vec<&str> = key.split('.').collect();
    match parts[..] {
        ["coins"] => e(s.set_coins(u16::try_from(number(v)?).map_err(|_| "too many")?)),
        ["counter"] => e(s.set_counter(number(v)?)),
        ["language"] => match v {
            "en" => e(s.set_english(true)),
            "ja" => e(s.set_english(false)),
            _ => Err("en or ja".into()),
        },
        ["level"] => e(s.set_level(index(v, "level")?)),
        ["night"] => e(s.set_night(on_off(v)?)),
        ["cleared"] => e(s.set_cleared(on_off(v)?)),
        ["treasure", n] => e(s.set_treasure(index(n, "treasure")?, on_off(v)?)),
        ["treasures"] => {
            let on = match v {
                "all" => true,
                "none" => false,
                _ => return Err("all or none".into()),
            };
            (1..=TREASURES).try_for_each(|n| e(s.set_treasure(n, on)))
        }
        ["chest", l, colour] => {
            let c = chests.ok_or("chests need --rom (the table is read from your cartridge)")?;
            let n = c.treasure(index(l, "level")?, colour).ok_or_else(|| {
                format!(
                    "level {l}, {colour}: no such chest ({})",
                    COLOURS.join(", ")
                )
            })?;
            e(s.set_treasure(n, on_off(v)?))
        }
        ["time", l] => e(s.set_best_time(index(l, "level")?, time(v)?)),
        ["times"] if v == "none" => (1..=LEVELS).try_for_each(|l| e(s.set_best_time(l, None))),
        ["golf", c] => {
            let r = if v == "none" { None } else { Some(byte(v)?) };
            e(s.set_golf(index(c, "course")?, r))
        }
        ["music", l] => e(s.set_music_coins(index(l, "level")?, on_off(v)?)),
        ["music"] => {
            let on = match v {
                "all" => true,
                "none" => false,
                _ => return Err("all or none".into()),
            };
            (1..=LEVELS).try_for_each(|l| e(s.set_music_coins(l, on)))
        }
        ["game"] if v == "none" => {
            s.drop_game();
            Ok(())
        }
        ["sram", off] => {
            let off = number(off)? as usize;
            if off >= s.bytes.len() {
                return Err(format!("{off:#x}: past the end"));
            }
            s.bytes[off] = byte(v)?;
            s.fix();
            Ok(())
        }
        _ => {
            let m = Mem::parse(key).ok_or("no such key (wl3save help)")?;
            e(s.set(m, byte(v)?))
        }
    }
}

fn time(v: &str) -> Result<Option<(u8, u8)>, String> {
    if v == "none" {
        return Ok(None);
    }
    let (m, sec) = v.split_once(':').ok_or("M:SS or none")?;
    Ok(Some((byte(m)?, byte(sec)?)))
}

fn show(s: &Save, chests: Option<&Chests>) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let _ = writeln!(o, "Records:");
    for c in s.copies() {
        let state = match (c.present, c.valid()) {
            (false, _) => "empty".to_string(),
            (true, true) => format!("valid (sum {:04X})", c.sum),
            (true, false) => format!(
                "BAD: sum {:04X}, stored {:04X} {:04X} {:04X} (the game clears it)",
                c.sum, c.stored[0], c.stored[1], c.stored[2]
            ),
        };
        let _ = writeln!(o, "  {:<11} at {:04X}: {state}", c.copy.name, c.copy.at);
    }
    if s.has_game() {
        for (name, stored, sum) in s.areas() {
            let ok = stored.iter().filter(|&&v| v == sum).count() >= 2;
            let _ = writeln!(
                o,
                "  {name}: {}",
                if ok {
                    format!("valid (sum {sum:04X})")
                } else {
                    format!("BAD: sum {sum:04X}, stored {stored:04X?}")
                }
            );
        }
    }
    let d = s.differences();
    if !d.is_empty() {
        let _ = write!(o, "  the game in progress differs from the progress in");
        for (m, g, p) in &d {
            let _ = write!(o, " {} ({g:02X}/{p:02X})", m.address());
        }
        let _ = writeln!(o, "\n  (shown: the game in progress; edits change both)");
    }
    if s.interrupted() {
        let _ = writeln!(
            o,
            "  a save was cut off (the game repairs the records when it starts)"
        );
    }
    if s.get(Mem::Ca(0)).is_none() {
        let _ = writeln!(o, "\nNo valid record: the game starts anew.");
        return o;
    }
    let _ = writeln!(o, "\nProgress:");
    let v = |r: Result<String, Error>| r.unwrap_or_else(|e| e.to_string());
    let _ = writeln!(
        o,
        "  saves         {}",
        v(s.counter().map(|n| n.to_string()))
    );
    let _ = writeln!(o, "  coins         {}", v(s.coins().map(|n| n.to_string())));
    let _ = writeln!(
        o,
        "  language      {}",
        v(s.english()
            .map(|e| if e { "English" } else { "Japanese" }.into()))
    );
    let _ = writeln!(o, "  level         {}", v(s.level().map(|n| n.to_string())));
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    let _ = writeln!(o, "  night         {}", v(s.night().map(yes)));
    let _ = writeln!(o, "  beaten        {}", v(s.cleared().map(yes)));
    let _ = writeln!(
        o,
        "  game          {}",
        if s.has_game() {
            "in progress (saved from the pause menu)"
        } else {
            "none in progress"
        }
    );
    let found = s.treasures_found().unwrap_or(0);
    let _ = writeln!(
        o,
        "  treasures     {found} of {TREASURES} (the game's count: {})",
        v(s.treasure_count().map(|n| n.to_string()))
    );
    let _ = writeln!(
        o,
        "\nLevels (treasures by chest, best time, all musical coins):"
    );
    for l in 1..=LEVELS {
        let chest_marks: String = match chests {
            Some(c) => COLOURS
                .iter()
                .map(|col| {
                    let n = c.treasure(l, col).unwrap_or(0);
                    if s.treasure(n).unwrap_or(false) {
                        format!("{col}:{n:>3} yes  ")
                    } else {
                        format!("{col}:{n:>3} -    ")
                    }
                })
                .collect(),
            None => String::new(),
        };
        let t = match s.best_time(l) {
            Ok(Some((m, sec))) => format!("{m}:{sec:02}"),
            Ok(None) => "-".into(),
            Err(e) => e.to_string(),
        };
        let m = if s.music_coins(l).unwrap_or(false) {
            "yes"
        } else {
            "-"
        };
        let _ = writeln!(o, "  {l:>2}  {chest_marks}time {t:>5}  coins {m}");
    }
    if chests.is_none() {
        let _ = writeln!(o, "  (with --rom the chests are named by level and colour)");
    }
    let _ = write!(o, "\nTreasures found:");
    let mut any = false;
    for n in 1..=TREASURES {
        if s.treasure(n).unwrap_or(false) {
            any = true;
            let _ = write!(o, " {n}");
        }
    }
    let _ = writeln!(o, "{}", if any { "" } else { " none" });
    let _ = writeln!(o, "\nGolf:");
    for c in 1..=4 {
        let r = match s.golf(c) {
            Ok(Some(n)) => n.to_string(),
            Ok(None) => "-".into(),
            Err(e) => e.to_string(),
        };
        let _ = writeln!(o, "  course {c}  {r}");
    }
    let _ = writeln!(o, "\nOther bytes (wl3save dump for all):");
    for m in [
        Mem::Ca(0x06),
        Mem::Ca(0x3b),
        Mem::Ca(0x3c),
        Mem::Ca(0x3d),
        Mem::Bank2(0x0d),
        Mem::Bank2(0x0e),
        Mem::Bank2(0x10),
    ] {
        if let Some(b) = s.get(m) {
            let _ = writeln!(
                o,
                "  {:<7} {b:02X}  {}",
                m.address(),
                describe(m).unwrap_or("(open)")
            );
        }
    }
    o
}

fn dump(s: &Save, kind: Kind) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let Some(c) = s
        .copies()
        .into_iter()
        .find(|c| c.copy.kind == kind && c.valid())
    else {
        return format!("no valid {kind:?} record\n");
    };
    let _ = writeln!(o, "{} at {:04X}:", c.copy.name, c.copy.at);
    let mut last: Option<&str> = Some("");
    for m in mems(kind) {
        let off = kind.offset(m).unwrap_or(0);
        let b = s.bytes[c.copy.at + off];
        let d = describe(m);
        let head = if d != last { d.unwrap_or("(open)") } else { "" };
        last = d;
        let _ = writeln!(
            o,
            "  {:04X}  {:<7} {b:02X}  {head}",
            c.copy.at + off,
            m.address()
        );
    }
    o
}

fn diff(a: &Save, b: &Save) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let where_ = |off: usize| -> String {
        for c in wl3save::COPIES {
            if (c.at..c.at + c.kind.size()).contains(&off) {
                let k = off - c.at;
                let m = mems(c.kind)
                    .into_iter()
                    .find(|&m| c.kind.offset(m) == Some(k));
                return match m {
                    Some(m) => format!("{} {}", c.name, m.address()),
                    None => format!("{} magic", c.name),
                };
            }
        }
        match off {
            0x0790..=0x07a0 | 0x07e0..=0x07f0 | 0x0fa0..=0x0fb0 => "sums".into(),
            0x2000..=0x7fff => "level areas".into(),
            _ => String::new(),
        }
    };
    let mut n = 0;
    for (i, (x, y)) in a.bytes.iter().zip(&b.bytes).enumerate() {
        if x != y {
            n += 1;
            if n <= 400 {
                let _ = writeln!(o, "  {i:04X}  {x:02X} -> {y:02X}  {}", where_(i));
            }
        }
    }
    let _ = writeln!(o, "{n} bytes differ");
    o
}
