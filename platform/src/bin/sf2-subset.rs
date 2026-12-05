// SPDX-License-Identifier: MIT
//! `sf2-subset IN.sf2 OUT.sf2 MAP.toml`: the SoundFont cut down to the presets an instrument
//! map plays (`rc_platform::sf2::subset`), as the built-in one of `music = instruments` is made
//! (docs/DEVELOPMENT.md, "Music by instruments").

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, map] = &args[..] else {
        eprintln!("usage: sf2-subset IN.sf2 OUT.sf2 MAP.toml");
        std::process::exit(2);
    };
    let run = || -> Result<(usize, usize, usize), String> {
        let font = std::fs::read(input).map_err(|e| format!("{input}: {e}"))?;
        let text = std::fs::read_to_string(map).map_err(|e| format!("{map}: {e}"))?;
        let presets = rc_platform::music::Map::parse(&text)?.presets();
        let cut = rc_platform::sf2::subset(&font, &presets)?;
        std::fs::write(output, &cut).map_err(|e| format!("{output}: {e}"))?;
        Ok((presets.len(), font.len(), cut.len()))
    };
    match run() {
        Ok((n, from, to)) => println!("{n} presets: {from} bytes -> {to} bytes ({output})"),
        Err(e) => {
            eprintln!("sf2-subset: {e}");
            std::process::exit(1);
        }
    }
}
