# WarioLand3Recomp

<p align="center"><img src="tools/icons/warioland3.svg" width="128" height="128" alt=""></p>

**Play *Wario Land 3* (Game Boy Color) natively on Windows, Linux (x86-64 and ARM64) and Android, or right in
your browser, from your own cartridge dump.** (macOS and iOS are switched off for now.)

**→ [Open the converter in your browser](https://gamerecomp.github.io/WarioLand3Recomp/)**: give it your
own cartridge dump and it builds the game for your system, or lets you play it right there.

WarioLand3Recomp is an unofficial project that rebuilds the game as a native program: no emulator. The game's
own code is translated ahead of time ("static recompilation") into native code and runs on a small Rust
replacement for the Color Game Boy's hardware, with SDL3 for the window, input and sound. It is built on the
toolchain of [TechnoMageRecomp](https://github.com/GameRecomp/TechnoMageRecomp) and its sister projects, and
like it written entirely in Rust.

> Unofficial fan project. Not affiliated with or endorsed by Nintendo.
> This repository contains **no game code and no game data**. You need your own dump of the cartridge.

## Supported dump

| Game | Dump |
|------|------|
| Wario Land 3 | `Wario Land 3 (World) (En,Ja)`, 2 MiB, SHA-256 `b625ed03…aec77406` |

Pinned by its checksum ([docs/TARGETS.md](docs/TARGETS.md)); the converter refuses any other file.

## State

**It runs.** The game's code is recompiled into Rust or native code (Cranelift) or WebAssembly, and each gives
the same pictures as the runtime's own interpreter, frame for frame, through the intro, the first level and
the game's attract demo so far. The hardware around it passes Blargg's CPU and timing tests, `cgb-acid2` and
61 of mooneye's 67 tests for the Color Game Boy. The SDL3 window has sound, gamepads, touch, saving, colour
correction, the tiles as textures (packs, smoothing by OmniScale at the screen's resolution, outline fonts), widescreen (16:9, 21:9) and
zoom-out with the level drawn around the original picture, and smoothed scrolling on displays faster than
60 Hz. The converter makes packages for every system from your dump; the browser page plays it in the
browser (tested in Firefox). Not yet played through; the packages for Windows and Android, the
page in other browsers and the smoothed scrolling are untested so far. See [docs/PLAN.md](docs/PLAN.md).

## Playing (once it is ready)

1. Download the converter for your system from the releases, or open the
   [converter page](https://gamerecomp.github.io/WarioLand3Recomp/).
2. `recomp convert "Wario Land 3 (World) (En,Ja).gbc" --system linux` (or `windows`, `android`,
   `linux-arm64`, `windows-arm64`) writes the game ready to run.
3. Or choose "Play in this browser" on the page: the game is converted and stored in your browser and runs
   there.
4. Options (window size, colours, gamepad layout, tiles and packs, widescreen, zoom, smoothed scrolling) are
   in `WarioLand3Recomp.cfg`, written with explanations on the first start, or in the menu (F1)
   ([docs/DEVELOPMENT.md](docs/DEVELOPMENT.md), "Keys and settings").

## The original, or improved: every change a setting

Out of the box the game is drawn improved: the view as wide as the window, its tiles smoothed, the text in a
round outline font, the motion smooth between frames, every sprite on a line shown, the music played by
instruments. The game itself plays as on a Color Game Boy. Everything that is not the original is a setting (in `WarioLand3Recomp.cfg` or the
menu, F1); switched off, the picture is the original's 160 × 144 again:

| Setting | What it changes | Default |
|---|---|---|
| `colors = lcd` | colours closer to the Color Game Boy's screen | raw (the game's own) |
| `frame_blend` | each picture blended with the one before | off |
| `sprite_limit = false` (menu: SPRITE LIMIT) | every sprite on a line drawn: the Color Game Boy shows ten a line, so where more share one (Wario beside enemies) some vanish for a frame. The game runs the same | off (every sprite drawn; `true`: the limit, as the original) |
| `language = english / japanese` (menu: LANGUAGE) | the game's language, whatever the title screen chose; set at once, and kept in the save when the game writes it | game (as the save has it) |
| `music = instruments` (menu: MUSIC) | the game's music played by a SoundFont's instruments (built in: GeneralUser GS's instruments the music needs; or yours: a `.sf2` in `music/` beside the settings, docs/DEVELOPMENT.md), read note by note from the sound chip; effects, the noise channel and what cannot be placed stay the chip's | original (the chip) |
| `tiles = plain / smooth`, `pack` | the picture drawn from tiles as textures; smoothed, a pack's pictures, an outline font for the text | smooth |
| `font` (menu: ROUND FONT) | the game's text drawn from the outline font that comes with the program (M PLUS Rounded 1c) instead of its pixel font; turns tiles on | on |
| `view = 16:9 / 21:9 / window`, `zoom` | more of the level around the unchanged picture (at a level's side the view stops there, no bars, the picture off the middle); with it, enemies and items made as far beyond the screen as the view reaches and a little more (up to 103 pixels, the game makes them 24 beyond it), so they are alive where they are seen: a change to the game that comes with the wider view | window, 100 |
| `interpolate` (menu: SMOOTH SCROLL) | the camera and the objects drawn between the game's frames, in fractions of a pixel: at 60 Hz each frame half way from the one before (half a frame later), on faster displays a picture each refresh | on |
| `fast_forward` | fast forward while Tab or the right trigger is held | on |
| `rewind` (menu: REWIND) | the game goes back while R, the left trigger or the on-screen button in the top left corner is held, a frame each frame, up to about two minutes (16 MiB of memory); every frame shown going back is the one the game showed | off |
| `show_fps` | the game's frames a second in the top left corner, and the display's rate (Hz) | off |
| `developer` (menu: DEVELOPER, ENABLED) | the menu's developer page shows its tools: GO TO any level (N1–E7, with its name) by day or night, the mini-golf or a boss fight; SET COINS; 100% SAVE | off |
| `menu` | the settings menu over the game (F1; Back + Start on a gamepad; the on-screen pad's menu button or Start + Select; Android's back button) | on |
| `touch` | the on-screen pad on touch screens | auto (when touched) |
| `rumble` | rumble when an attack lands, a ground pound hits, a block breaks or Wario is hurt, and pulses while he burns, is stung or shocked (not as a charge starts): a gamepad's motors, else the phone's vibration (window and browser) | on |

The browser player has the same settings and the same menu (F1, or its Settings button), all but the window's
size and vsync, kept by the browser: widescreen and zoom, enemies made for the wider view, smoothed scrolling,
tiles as textures, smoothed or from a pack (its "Add pack" button keeps a pack's folder in the browser), the
music by instruments (built in; "Add SoundFont" keeps another in the browser). Its "Save
file" button exports the save as `WarioLand3.json` and imports one, or an emulator's `.sav`; the buttons hide while
the mouse rests, and "Sound" turns the sound off and on. What the runtime does to run faster (lifted code,
skipped waiting loops) gives the original's pictures frame for frame and needs no setting.

## Saves

The game saves into `WarioLand3.json` (in the user directory, or the browser's storage): readable, every
value by name, with when and how long you played. A `.sav` from an emulator, named `WarioLand3.sav`, is read
when there is no JSON yet. `wl3save` (in this repository, `cargo run --release -p warioland3-save -- help`)
shows and edits a save: coins, treasures, best times, golf, musical coins, day or night, every byte; it also
converts between the JSON and a `.sav`. The format: [docs/SAVES.md](docs/SAVES.md).

## For developers

How it works and how to build it: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Rules: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE) applies to the code in this repository. The game is the property of its rights holders.

`tiles = smooth` uses OmniScale, ported from [SameBoy](https://github.com/LIJI32/SameBoy): Copyright (c)
2015-2026 Lior Halphon, under the Expat (MIT) licence, whose notice is in `platform/src/omniscale.rs` and
`LICENSES/OmniScale.txt`. The outline font is M PLUS Rounded 1c Bold (Copyright 2016 The Rounded M+
Project Authors, SIL Open Font License 1.1, `LICENSES/MPLUSRounded1c.txt`), cut down to the characters of
the game's text. `music = instruments` plays with [RustySynth](https://github.com/sinshu/rustysynth)
(Copyright (C) 2021–2022 Nobuaki Tanaka, MIT, `LICENSES/rustysynth.txt`) and the instruments it needs cut
out of the SoundFont [GeneralUser GS](https://www.schristiancollins.com) v2.0.3 by S. Christian Collins
(`LICENSES/GeneralUser-GS.txt`, which allows using and changing it in software). Every
package carries `LICENSES.txt` (and the page links it): these licences and
those of the crates and libraries the program is made of, SDL3 among them (`recomp licenses`).
