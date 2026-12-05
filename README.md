# WarioLand3Recomp

<p align="center"><img src="tools/icons/warioland3.svg" width="128" height="128" alt=""></p>

<p align="center"><b><i>Wario Land 3</i> (Game Boy Color, 2000), rebuilt as a native program:<br>
widescreen, smooth, sharp at any size, its music played by real instruments.</b></p>

<p align="center"><b>→ <a href="https://gamerecomp.github.io/WarioLand3Recomp/">Open the converter in your browser</a> ←</b><br>
Give it your own cartridge dump: it builds the game for Windows, Linux, Android or the Nintendo Switch
(homebrew), or plays it right there.</p>

> Unofficial fan project, not affiliated with or endorsed by Nintendo. This repository contains **no game code
> and no game data**: you need your own dump of the cartridge.

## What it is

WarioLand3Recomp is not an emulator. The game's own code is translated ahead of time ("static
recompilation") into native code and runs on a small replacement for the Color Game Boy's hardware, written
in Rust, with SDL3 for the window, input and sound. The game plays as on the console, frame for frame;
around it comes what the console could not do:

- **Widescreen**: the view as wide as your window (or 16:9, 21:9, zoomed out), the level drawn around the
  original picture, enemies and items alive as far as you can see. Menus and the map keep their frames to
  the edges.
- **Smooth**: the camera and every object moved in fractions of a pixel between the game's frames.
- **Sharp at any size**: the tiles smoothed at your screen's resolution (OmniScale), the game's text drawn in a
  round outline font, or the pictures of a texture pack.
- **Music by instruments**: the game's music read note by note from the sound chip and played by a SoundFont's
  instruments (one comes built in); the sound effects stay the chip's.
- **No flicker**: every sprite drawn, where the console showed only ten on a line.
- **Comfort**: readable saves, fast forward and rewind, gamepads with rumble, touch controls, English or Japanese at any
  time, a settings menu over the game.

Every one of these is a setting. Switched off, you get the original 160 × 144 picture and the chip's sound.

## Getting started

**You need** the cartridge's dump `WarioLand3.gbc` (2 MiB, SHA-256 `b625ed03…aec77406`). It
is checked by its checksum, no other file is accepted, and it never leaves your machine.

**In the browser** (easiest): open the [converter page](https://gamerecomp.github.io/WarioLand3Recomp/), choose
your dump, then

- **play in the browser**: the game is converted and kept in your browser, ready for the next time; or
- **build for your system**: Windows (`.exe`), macOS (an app, Apple silicon and Intel), Linux (AppImage,
  x86-64 or ARM64), Android (APK), iOS (IPA, to sideload) or the Nintendo Switch (homebrew `.nro`).

**On your machine**: download the converter for your system from the
[releases](https://github.com/GameRecomp/WarioLand3Recomp/releases), unpack it and run

```sh
recomp convert "WarioLand3.gbc" --system linux
```

(or `windows`, `windows-arm64`, `macos`, `linux-arm64`, `android`, `ios`, `switch`). The game is written to `out/`. A Linux
AppImage starts as it is, or with `--appimage-extract-and-run` where FUSE is missing.

**On a Nintendo Switch** that runs homebrew: copy `WarioLand3-switch.nro` to `/switch/` on the SD card and
start it from the homebrew menu (best opened over a game, holding R, which gives it the console's full
memory). The game's code and your dump are inside the `.nro`; nothing else is needed. The controls are the
Switch's: the d-pad or left stick, A and B as on the Game Boy, + and − as Start and Select, − and +
together for the settings menu, ZR held for fast forward, ZL for rewind.

**On macOS** the app is not notarized: the first time, open it with right-click → Open (or run
`xattr -cr WarioLand3.app` once). **On iOS** the IPA is unsigned: install it with a sideloading tool such
as AltStore or Sideloadly, which signs it for your device (the game's code is inside the app).

## Controls

| | Keyboard | Gamepad | Touch screen |
|---|---|---|---|
| Move | arrow keys | d-pad or left stick | on-screen pad |
| A / B | X / Z | right / bottom face button (or by an Xbox pad's labels) | on-screen buttons |
| Start / Select | Enter / Backspace | Start / Back | on-screen buttons |
| Settings menu | F1 | Back + Start | menu button (top right) or Start + Select; Android: back |
| Fast forward | Tab (held) | right trigger (held) | |
| Rewind (when on) | R (held) | left trigger (held) | button in the top left corner (held) |
| Full screen | F11 or Alt+Enter, Escape to leave | | always on Android |

The keys can be changed in the settings file (`key_up`, `key_a`, … `key_fast_forward`, `key_rewind`).

## Settings

**F1** opens the menu over the game, which waits meanwhile. Most changes show at once (the menu says which wait
for the next start); "save and close" keeps them. Everything is also in `WarioLand3Recomp.cfg`, written with
explanations on the first start, in your user directory:

| System | User directory |
|---|---|
| Windows | `%APPDATA%\GameRecomp\WarioLand3Recomp\` |
| macOS | `~/Library/Application Support/GameRecomp/WarioLand3Recomp/` |
| Linux | `~/.local/share/GameRecomp/WarioLand3Recomp/` |
| Android | the app's own storage |
| Nintendo Switch | `sdmc:/switch/WarioLand3Recomp/` on the SD card (also `log.txt`, what the program printed) |
| Browser | the browser's storage for the page |

| Setting (menu) | What it does | Default |
|---|---|---|
| `view` (VIEW) | `window`: as wide (or as tall) as the window; `16:9`, `21:9`; `original`: 160 × 144 | `window` |
| `zoom` (ZOOM) | `75` or `50`: more of the level around the picture | `100` |
| `interpolate` (SMOOTH SCROLL) | motion drawn between the game's frames: at 60 Hz half way, on faster displays at every refresh | on |
| `tiles` (TILES), `pack` (PACK) | `smooth`: tiles smoothed at the screen's size; `plain`: their pixels as they are; `off`: the plain picture; a texture pack from `packs/` | `smooth` (Switch: `plain`) |
| `font` (ROUND FONT) | the game's text in the round outline font instead of its pixel font | on |
| `music` (MUSIC) | `instruments`: the music by a SoundFont's instruments; `original`: the sound chip | `instruments` |
| `volume` (VOLUME) | 0 to 100 | `100` |
| `sprite_limit` (SPRITE LIMIT) | `true`: ten sprites a line as on the console, flicker included | off |
| `language` (LANGUAGE) | `english` or `japanese`, whatever the title screen chose; `game`: as the save has it | `game` |
| `colors` (COLOURS) | `lcd`: colours closer to the Color Game Boy's screen; `raw`: as the game stores them | `raw` |
| `frame_blend` (FRAME BLEND) | each picture blended with the one before | off |
| `scale`, `fullscreen`, `integer_scale`, `vsync` (WINDOW SIZE, FULL SCREEN, WHOLE PIXELS, VSYNC) | the window | |
| `gamepad` (POSITION / LABELS) | A and B by position (`positional`, as on the Game Boy) or by an Xbox pad's labels (`labels`) | `positional` |
| `touch` (TOUCH PAD) | the on-screen pad: `auto` (once you touch the screen), `on`, `off` | `auto` |
| `rumble` (RUMBLE) | when an attack lands, a ground pound hits, a block breaks or Wario is hurt: the gamepad's motors, else the phone's vibration | on |
| `rewind` (REWIND) | held, the game goes back a frame each frame, up to about two minutes (16 MiB of memory); each frame shown going back is one the game showed | off |
| `fast_forward`, `show_fps`, `menu` (FAST FORWARD, SHOW FPS) | the fast forward key, the frame rate in a corner, the menu itself | on, off, on |

**Your own music**: a General MIDI SoundFont (`.sf2`) in `music/` of the user directory takes the built-in
one's place, and `music/instruments.toml` there chooses the instruments. **Texture packs** go into `packs/`.
Both: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

The browser has the same menu (F1, or the Settings button) and settings, all but the window's, plus buttons to
add a pack or a SoundFont, to export or import the save, and to mute the sound.

## Saves

The game saves into `WarioLand3.json` in the user directory: readable, every value by name, with when and how
long you played. Coming from an emulator? Put its battery save there as `WarioLand3.sav`: it is read when
there is no JSON yet (in the browser, "Save file" imports it).

`wl3save` (in this repository: `cargo run --release -p warioland3-save -- help`) shows and edits a save
(coins, treasures, best times, golf, musical coins, day or night) and converts between JSON and `.sav`. The
format: [docs/SAVES.md](docs/SAVES.md).

## Known limitations

- Checked in long scripted runs, frame for frame against the reference, and by hand; not yet played through
  from start to end on every system. The Windows and Android packages and browsers other than Firefox have
  had the least testing; the Switch's only in an emulator so far.
- Music by instruments: a few sound effects that share a channel with the music can come out as
  instruments, and not every song's instruments are tuned by ear yet.
- English and Japanese only.
- macOS and iOS packages have not been tried on devices yet; the macOS app is not notarized and the iOS app
  needs a sideloading tool.

Found a problem? [Open an issue](https://github.com/GameRecomp/WarioLand3Recomp/issues). Please never attach
the game's files or recordings of it.

## For developers

How it works and how to build and test it: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). The plan and decisions: [docs/PLAN.md](docs/PLAN.md); what was
found about the game: [docs/RESEARCH.md](docs/RESEARCH.md). Rules for contributions:
[CONTRIBUTING.md](CONTRIBUTING.md). It is built on the toolchain of
[TechnoMageRecomp](https://github.com/GameRecomp/TechnoMageRecomp) and its sister projects, and like them
written entirely in Rust.

## Credits and licences

[MIT](LICENSE) applies to the code in this repository. *Wario Land 3* is the property of its rights holders.

- **OmniScale** (`tiles = smooth`), ported from [SameBoy](https://github.com/LIJI32/SameBoy): Copyright (c)
  2015-2026 Lior Halphon, Expat (MIT) licence (`LICENSES/OmniScale.txt`; notice in
  `platform/src/omniscale.rs`).
- **M PLUS Rounded 1c** Bold, the outline font: Copyright 2016 The Rounded M+ Project Authors, SIL Open Font
  License 1.1 (`LICENSES/MPLUSRounded1c.txt`), cut down to the game's characters.
- **[RustySynth](https://github.com/sinshu/rustysynth)**, the synthesizer: Copyright (C) 2021–2022 Nobuaki
  Tanaka, MIT (`LICENSES/rustysynth.txt`).
- **[GeneralUser GS](https://www.schristiancollins.com)** v2.0.3 by S. Christian Collins, the instruments: its
  licence allows using and changing it in software (`LICENSES/GeneralUser-GS.txt`); cut down to the
  instruments the game's music plays.
- **SDL3** and the Rust crates the program is made of: every package carries `LICENSES.txt` with all their
  licences (the converter page links it; `recomp licenses` writes it).
