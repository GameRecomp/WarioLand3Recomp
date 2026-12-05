# Development

<img src="../tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

## Setup

```sh
git config core.hooksPath tools/hooks    # once per clone: audit before each commit, commit message check
```

- Rust stable (`rust-toolchain.toml` adds rustfmt, clippy and `wasm32-unknown-unknown`).
- **SDL3** for development builds: the system's library is linked (`libSDL3.so`, `SDL3.dll` or the macOS
  framework, found through pkg-config or vcpkg). Ubuntu 25.04 and later: `apt install libsdl3-dev`; older
  systems build SDL3 from source once, or use `--features sdl-static` below.
- **SDL3 from source, linked statically** (as CI and the templates do): `cargo build -p warioland3 --features
  sdl-static`. Needs CMake and a C compiler for SDL itself, and on Linux the headers of the window systems and
  sound servers SDL builds in:

  ```sh
  sudo apt install cmake build-essential libx11-dev libxext-dev libxrandr-dev libxcursor-dev libxfixes-dev \
    libxi-dev libxss-dev libxtst-dev libxkbcommon-dev libwayland-dev libegl1-mesa-dev libgles2-mesa-dev \
    libdrm-dev libgbm-dev libasound2-dev libpulse-dev libudev-dev libdbus-1-dev
  ```

- Your dump: copy `WarioLand3.gbc` into `orig/` (git-ignored). Never commit it, never
  upload it, never attach it to an issue.

## Commands

```sh
cargo run -p rc-cli -- info "orig/WarioLand3.gbc"   # header facts and the manifest match
cargo run -p rc-cli -- identify orig/*.gbc                              # which pinned dump a file is
cargo run -p warioland3                      # the shell: finds the dump in orig/, opens the window
cargo run -p warioland3 -- --check           # identify and stop
cargo run -p warioland3 -- --headless --frames 600
tools/test-roms && cargo test --release -p rc-runtime -- --ignored   # Blargg, cgb-acid2, mooneye
tools/audit.sh                               # what the pre-commit hook runs
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cargo check --target wasm32-unknown-unknown -p rc-platform -p warioland3-web -p rc-web   # the browser side
```

Discovery (M2): play with a trace, then build the code map from every trace you have:

```sh
RC_TRACE=code RC_TRACE_OUT=traces/world-n1.txt cargo run --release -p warioland3
cargo run --release -p rc-cli -- discover --trace traces/world-n1.txt --trace traces/... "orig/WarioLand3.gbc"
```

It prints the coverage per bank and the problems (overlapping code, illegal opcodes, each with where the
path came from) and writes `generated/warioland3/codemap.json`. Traces stay local (`traces/`).

Lifting (M3): after `discover`, `lift` writes the Rust into `generated/warioland3/` (never committed), and
the next build of the shell includes it (16 s for a release build on 16 cores here):

```sh
cargo run --release -p rc-cli -- lift --trace traces/a.txt --trace traces/b.txt "orig/WarioLand3.gbc"
cargo build --release -p warioland3              # warns if game.toml changed since the lift
RC_MODE=interp|lifted target/release/warioland3  # force one (default: lifted when built in)
RC_CODE=generated/warioland3/code-x86_64-sysv.bin target/release/warioland3   # Cranelift's code (recomp native)
RC_FRAMEHASH=/tmp/l.txt RC_MODE=lifted ...; RC_FRAMEHASH=/tmp/i.txt RC_MODE=interp ...; cmp /tmp/l.txt /tmp/i.txt
cargo test -p rc-difftest                        # every instruction form, lifted against interpreted
```

A whole session, played in the window, compared on both:

```sh
RC_RECORD=traces/session.txt RC_TRACE=code RC_TRACE_OUT=traces/session-code.txt cargo run --release -p warioland3
tools/compare-runs traces/session.txt
```

(`RC_TRACE=code` runs the interpreter, so the recording and the trace come from the same session.)

`RC_TRACE=misses` lists the ROM addresses the dispatcher had to interpret (none should be left).

Without input the game plays its attract demo, a session that needs no hands:

```sh
RC_TRACE=code RC_TRACE_OUT=traces/attract-demo.txt target/release/warioland3 --headless --frames 30000
for m in interp lifted; do RC_MODE=$m RC_FRAMEHASH=/tmp/demo-$m.txt target/release/warioland3 --headless --frames 30000; done
RC_CODE=generated/warioland3/code-x86_64-sysv.bin RC_FRAMEHASH=/tmp/demo-native.txt target/release/warioland3 --headless --frames 30000
node tools/play-node.mjs "orig/WarioLand3.gbc" generated/warioland3/code.wasm 30000 - /tmp/demo-wasm.txt
```

All four give the same hashes (checked 2026-12-03).

The converter (M7), as the release page offers it, from the dump and a shell template:

```sh
CARGO_TARGET_DIR=target/template RC_NO_GENERATED=1 cargo build --release -p warioland3 --features sdl-static
cargo run --release -p rc-cli -- template --system linux --shell target/template/release/warioland3 -o templates/template-linux.zip
cargo run --release -p rc-cli -- licenses -o LICENSES.txt   # what template puts in every package
cargo run --release -p rc-cli -- convert --system linux "orig/WarioLand3.gbc"   # out/WarioLand3-linux.zip (an AppImage with an AppImage template; Windows: one WarioLand3-windows.exe)
cargo run --release -p rc-cli -- seeds --trace traces/a.txt ...   # after new traces: the converter's seeds
```

Android: `tools/build-android OUT.apk` (needs the SDK, the NDK, a JDK and CMake; see the script), then
`recomp template --system android --shell OUT.apk -o templates/template-android.zip`. The templates
workflow (`templates.yml`) builds every system's template on GitHub's runners; the Pages workflow calls it
on every push to main, so the page always has a template for each system `platforms.json` offers (and
fails without one), and the release workflow attaches a converter per desktop system with all of them.

An AppImage template takes `--appimage-runtime runtime-x86_64 --icon tools/icons/warioland3.svg` (the
type2-runtime from github.com/AppImage/type2-runtime). `recomp native` writes the code blob alone; the
shell runs it as `RC_CODE=file`.

The browser (M8):

```sh
tools/build-web build/site templates        # the site: web/, the two modules, the templates if given
cargo run --release -p rc-cli -- wasm "orig/WarioLand3.gbc"   # generated/warioland3/code.wasm
node tools/play-node.mjs ROM generated/warioland3/code.wasm 3000 traces/session.txt /tmp/h.txt   # frame hashes
cargo build --release --target wasm32-unknown-unknown -p rc-difftest && node tools/difftest-wasm.mjs
node tools/test-web.mjs build/site ROM      # the page in headless Firefox (needs geckodriver)
python3 -m http.server -d build/site        # then http://localhost:8000/ (OPFS needs localhost or https)
```

`play.html?rom=URL&code=URL` takes the dump and the code module from URLs instead of the browser's storage
(local tests; serve them only on your own machine).

## Systems

`platforms.json` lists the systems packages are made for, all of them `true`. A system set `false` is
switched off: the converter page leaves it out and `recomp convert`/`template` refuse it; its code stays, and
its jobs in `.github/workflows/templates.yml` (and `ci.yml`, `release.yml`) are the other place to switch.
macOS: the universal shell (Apple silicon and Intel, ad-hoc signed) in an app bundle, the code beside it;
iOS: the shell with its code section `__TEXT,__rcode` filled, in an unsigned IPA a sideloading tool signs.

### Nintendo Switch (homebrew)

The Switch's shell is built inside devkitPro's Docker image, pinned by digest (as the templates workflow's
job `switch` does); `tools/build-switch` fetches and pins the rest: SDL3 release-3.4.18 (commit `829a65d7`)
with the Switch backend of [neomody77/sdl3-switch](https://github.com/neomody77/sdl3-switch) (commit
`182e5112`, its `sdl3-switch.patch` checked by SHA-256 and applied with `git apply -p3`), built as a static
library with devkitPro's `Switch.cmake`; rustup and the nightly of `switch/rust-toolchain.toml`; std built
for `switch/aarch64-nintendo-switch-newlib.json` (`-Zbuild-std`) from a copy of its source whose libc is
patched for aarch64 Horizon (`switch/libc-horizon-aarch64.patch`; the libc crate checked against std's lock
file); the game program as a static library; devkitA64's gcc links it with SDL3, Mesa's EGL/GLES, libnx and
newlib; elf2nro makes the `.nro` with the icon (the SVG rendered by the build script, feature `nro-info`)
and the NACP (nacptool: "Wario Land 3", GameRecomp, `VERSION`).

```sh
docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp/home -v "$PWD:/src" -w /src \
  devkitpro/devkita64@sha256:1fc388c3a0d34bd2045a6dadcb1020e069d5f876a187fd705de14b4440c00282 \
  tools/build-switch build/WarioLand3-shell.nro            # about 2 GB image; build/switch/, target/switch/
cargo run --release -p rc-cli -- template --system switch --shell build/WarioLand3-shell.nro \
  -o templates/template-switch.zip
cargo run --release -p rc-cli -- convert --system switch "orig/WarioLand3.gbc"   # out/WarioLand3-switch.nro
```

The `.nro` goes to `/switch/` on the SD card and starts from the homebrew menu (launched over a game, as
"title override", it gets the most memory). The user directory is `sdmc:/switch/WarioLand3Recomp/`; the
program writes what it prints into `log.txt` there.

**In an emulator** (no Switch here): Ryubing (a maintained Ryujinx; 1.4.0, `ryujinx-1.4.0-linux_x64.tar.gz`
from git.ryujinx.app, SHA-256 `a1fba9f2…a19307eeb9`) runs homebrew without keys or firmware. Never give it
Nintendo's keys or system files; none are needed. Run it in a container (Debian with Xvfb, xdotool,
ImageMagick, Mesa's GL and Vulkan drivers), never on your own display: Vulkan on lavapipe, the software
page table (the host-mapped memory modes abort in Docker), SDL's disk driver to capture the sound:

```sh
Xvfb :99 -screen 0 1280x800x24 &
DISPLAY=:99 HOME=/tmp/emu SDL_AUDIO_DRIVER=disk SDL_AUDIO_DISK_OUTPUT_FILE=/tmp/sound.raw \
  publish/Ryujinx --no-gui --memory-manager-mode SoftwarePageTable --input-profile-1 keys --input-id-1 0 \
  out/WarioLand3-switch.nro                                # its SD card: /tmp/emu/.config/Ryujinx/sdcard/
DISPLAY=:99 xdotool key z                                  # the keyboard: Z = A, X = B, arrows; + and -
DISPLAY=:99 xwd -root -silent | convert xwd:- shot.png     # keep screenshots and sound out of the repository
```

Ryujinx's + is SDL's `+` key, which a US layout has only with Shift: the input profile `keys`
(`.config/Ryujinx/profiles/keyboard/keys.json`, its default keyboard profile with `button_plus` and
`button_minus` on other keys, say P and M) makes + and − reachable, so − and + together open the menu.
The emulated console runs the game at 31 to 39 frames a second there (software rendering), enough to
see that the program starts, finds the code and the dump, draws, sounds and reads the pad (the title is
reached after about 100 s; A through the story, the temple's talk, then the map and the first level).

## VS Code (optional)

`CMakeLists.txt` is a front end over cargo for IDEs (CMake Tools; nothing is compiled by CMake itself):

```sh
cmake --preset release && cmake --build --preset release     # lift if needed, build (build/release/bin/)
cmake --build --preset release --target run                  # play (RC_ROM: your dump, orig/ by default)
cmake --build --preset release --target run-headless         # the first level by script, no window
ctest --preset release                                       # audit, fmt, clippy, cargo test
```

Presets: `release`, `dev` (full debug information), `template` (the converter's shell). `.vscode/` has the
tasks (Ctrl+Shift+B builds) and launch configurations for gdb (`rust-gdb`) and, on Windows, the Visual
Studio debugger.

## Run options

| Option | Meaning |
|--------|---------|
| `ROM` (argument), `RC_ROM` | the dump to run; else the first known one in `orig/`, then in `data/` beside the program |
| `--headless`, `RC_HEADLESS` | no window (the null backend) |
| `--frames N`, `RC_FRAMES` | stop after N frames |
| `--scale N`, `--fullscreen`, `--integer-scale` | the window |
| `--check` | identify the dump and stop |
| `--any-rom` | run a cartridge the manifest does not pin (test ROMs) |
| `RC_SCREENSHOT=a.png@N,b.png@M` | headless: the picture (or the wider view) of frame N as PNG (keep them out of the repository) |
| `RC_TELEPORT=L[n]@N` | headless and in the window: at frame N into level L (1–25, `n` at night), or `golf@N` to the mini-golf, or `bossK@N` to boss K (1–10), `final@N` to the last fight, as the developer menu does (needs a save with a game, `RC_USER_DIR`) |
| `RC_INPUT=N:buttons:frames,...`, `RC_INPUT=@file` | hold buttons (`udlrabst`) from frame N for some frames, headless and in the window |
| `RC_VIEW=WxH` | headless: a wider view of W × H pixels (M6c), as `view` and `zoom` give the window |
| `RC_VIEW=WxH@N`, `RC_VIEW_BEFORE=WxH` | headless: that view from frame N on, before it the screen's size or `RC_VIEW_BEFORE` (a phone turned from portrait; compare with a run wide from the start) |
| `RC_WINDOW_SHOT=file.png@N` | the window: what it shows at frame N |
| `RC_REWIND=N:frames,...` | headless: rewind on, held from frame N for some frames (with `RC_FRAMEHASH`, the frames shown going back are the earlier ones in reverse) |
| `RC_WINDOW_RESIZE=WxH@N` | the window: made W × H at frame N, as a player drags it (with `view = window`, the view follows) |
| `RC_CODE=file` | run a native code blob (`recomp native`) instead of the lifted Rust |
| `RC_PROFILE=1` | at exit, a frame's time split into PPU, APU, host and the rest |
| `RC_USER_DIR` | where saves go (default: SDL's per-user directory; headless runs save only when this is set) |
| `RC_FRAMEHASH=file` | each frame's picture hash, one per line (compare runs) |
| `RC_VIEWHASH=file` | headless: each frame's wider view hashed (its pixels, the screen's place in it, its tile layer, which this turns on), one per line: to hold the view's drawing to an earlier build's |
| `RC_TILE_LAYER=1` | headless: the tile layer recorded (to time it with `RC_PROFILE`) |
| `RC_TRACE=code`, `RC_TRACE_OUT=file` | the run trace for the discovery (default `traces/run-<pid>.txt`) |
| `RC_TRACE=pc`, `RC_TRACE_FROM=N`, `RC_TRACE_TOP=N` | the most executed addresses (from frame N on) |
| `RC_WATCH=c09c,d548@N` | print these bytes every N frames |
| `RC_RECORD=file` | write the buttons of every frame (a window session), replayable with `RC_INPUT=@file` |
| `RC_MODE=interp|lifted` | the interpreter or the lifted code (default: lifted when built in) |
| `RC_TRACE=misses` | the ROM addresses the dispatcher interpreted (headless summary always counts them) |
| `RC_NO_GENERATED=1` (build) | build without `generated/`, as CI does |
| `RC_MUSIC=instruments\|original`, `RC_SOUNDFONT=file.sf2` | headless: the setting `music` for this run, the SoundFont (else as the window finds it) |
| `RC_WAV=file.wav` | headless: the sound as heard, written at the end (the instruments in it when they play) |
| `RC_MUSIC_MIDI=file.mid` | headless: the notes read from the sound unit as a MIDI file, as the instruments get them (no SoundFont needed; without one the channels read are muted in `RC_WAV`) |
| `RC_MUSIC_LOG=1`, `=raw` | headless: each note read on stderr (the wave channel's id in hex, for the map), with `raw` the sound unit's register writes too |

Planned: `RC_TRACE=io,fps`, `--bench N`.

`recomp disasm ROM BANK:ADDR [COUNT]` prints the code at an address. Disassembly is for looking only: never
commit, paste or upload it (CONTRIBUTING.md).

## Keys and settings

Arrows: the pad · X: A · Z: B · Enter: Start · Backspace: Select · Tab (held): fast forward ·
Alt+Enter or F11: full screen · Escape: leave full screen. Gamepads: the d-pad or the left stick, the
right face button A and the bottom one B (or by an Xbox pad's labels), Start, Back as Select, the right
trigger for fast forward. A touch screen gets an on-screen pad. On Android the game always has the whole
screen (SDL hides the system bars while the window is fullscreen; a swipe from the edge shows them for a
moment).

Everything is in `WarioLand3Recomp.cfg` in the user directory (`RC_USER_DIR`, else SDL's per-user
directory, e.g. `~/.local/share/GameRecomp/WarioLand3Recomp/` on Linux), written with explanations on the
first start; the command line's `--scale`, `--fullscreen` and `--integer-scale` win over it.

Everything that is not the original is a setting, with the defaults the README's table ("The original, or
improved") gives; `fast_forward = false` and `menu = false` switch off fast forward and the menu, and
`show_fps = true` shows the game's frames a second in the top left corner (window and browser), and beside
them the display's rate in Hz (in the window as measured from the pictures presented).

The menu's last page, **DEVELOPER**, holds tools for working on the game: ENABLED (`developer = true`,
kept with SAVE AND CLOSE) shows them. GO TO chooses a level by the map's code and name (N1–N6, W1–W6, S1–S6,
E1–E7, the game's order 1–25; the names read from the cartridge's map pictures, `games/warioland3/src/names.rs`,
cut to the line), MINI-GOLF, a BOSS (1–10: N1, N4, N6, W1, W2, W3, W4, S1, E1 twice; the fight's room entered through its door
as the game does, Wario then put where the fight is, `rc_platform::BOSSES`; for E1's swamp boss ride the turtle
to the right and climb the lattice where it stops) or the LAST BOSS; then TIME OF DAY (day or night; levels only) and START. The mini-golf
is reached as the map is, which is then switched to the golf's choice of courses (a course costs the
game's coins, as ever). SET COINS (left and right in hundreds, A sets them) and 100% SAVE (every treasure, every
level's musical coins, the game beaten) change the progress at once, in WRAM where the running game keeps
it and in the save as the save editor would (`games/warioland3/src/progress.rs`); the menu stays open. The
map shows the new progress when it is drawn again. Going there starts the console
again with the save as it is, the game in progress dropped and the level and the time of day set (as
`warioland3-save` does), and presses A on the title and the map, unpaced, until the level shows (a few
hundred frames). **The save is changed so** once the game writes it: a game in progress (saved in a
level) is gone. Without a save that has a game (a new cartridge) nothing happens.

**F1** (or Back and Start together on a gamepad; on a touch screen the on-screen pad's menu button in the
top right corner, or Start and Select together; Android's back button) opens the settings menu over the game, which waits: up and down choose, left and right (or
Enter / A) change, "save and close" writes the file, Escape / B closes
without saving. It shows 16 lines at a time and scrolls with the chosen one (a bar at the right edge). Most changes show at once; vsync, colours and tiles take effect at the next start (the
menu says so). `RC_MENU=N` opens it at frame N, for `RC_WINDOW_SHOT`. A line PACK chooses among the folders in
`packs/` (at the next start).

The browser player has the same menu and settings (F1, its bar's Settings button, Back and Start, the on-screen
pad's menu button or Start and Select), all but the window's size and vsync; there every change takes effect at
once. The settings are the file's text in local storage (`warioland3.cfg`); "Add pack" copies a pack's folder
into the browser's storage (`packs/NAME/`), which PACK then offers. "Save file" exports the save (the JSON) and
imports a JSON or raw `.sav` (`wl3_import_save` checks and converts it). "Sound" turns the sound off and on
(remembered as `warioland3.muted`); the bar hides after three seconds without the mouse moving. The canvas takes
the screen's own pixels (`device-pixel-content-box`): sized from the pixel ratio it could be a pixel off, and the
browser's stretching then doubled rows (lines across smoothed tiles). `games/warioland3-web/src/shell.rs` keeps
the settings, the menu, the wider view (Wario Land 3's surroundings, the window's `wide.rs`), the smoothing between
frames and the tiles (the shared atlas, `rc_platform::atlas`) and lays out each picture; `web/player.js` draws it
with WebGL 2.

## Music by instruments (M6d)

`music = instruments` (menu: MUSIC) plays the game's music by a SoundFont's instruments: the APU's register
writes are read as notes (`rc_hw::music`: a trigger a note at its frequency's key, bends, chords from
arpeggios, the envelope's loudness), the instrument map turns them into MIDI messages and `rustysynth` (pure
Rust) plays them into the chip's samples, the channels it plays muted on the chip. Effects that cannot be placed
(the first channel's sweep at work, a wave rewritten while it plays) and the noise channel stay the chip's.

- **The SoundFont**: on by default with the built-in one, `assets/music/GeneralUser-GS-subset.sf2` (5 MB,
  built into the game module, the page's too): the instruments the map plays (7 programs and the drum kit's
  4 keys) cut out of [GeneralUser GS](https://www.schristiancollins.com) v2.0.3 by S. Christian Collins
  (32 MB; its licence, `LICENSES/GeneralUser-GS.txt`, allows using it in software and changing it; it asks
  not to link its download files, so ours is a copy of our own). Made again (a new map, a new version) with
  `cargo run --release -p rc-platform --bin sf2-subset -- GeneralUser-GS.sf2
  assets/music/GeneralUser-GS-subset.sf2 assets/music/warioland3.toml` from the file of commit 684543d5 of
  github.com/mrbumpy409/GeneralUser-GS (SHA-256 9575028c…a5152688cfe); the audit holds the cut file to
  its SHA-256 (`tools/audit.sh`: update both) and refuses every other `.sf2`, `.mid` and `.wav`. A map of
  your own playing other programs needs a full SoundFont: the first `.sf2` file in `music/` of the user
  directory (beside `WarioLand3Recomp.cfg`, e.g. `~/.local/share/GameRecomp/WarioLand3Recomp/music/`) or
  in `packs/NAME/music/` of the pack chosen takes the built-in one's place. It is read when the setting
  first asks for it (at the start, or when chosen in the menu); one added while the program runs needs a
  new start.
- **The map**: `assets/music/warioland3.toml` (built in; ours, ids and program numbers only, explained in the
  file): the channels played (1–3; the noise as drums when 4 is added), a General MIDI program per square duty,
  the wave channel a bass below a key and else by its shape (soft, hollow, bright) or by its id, drum keys for
  the noise's kinds, chords, a gain. `music/instruments.toml` (user directory or pack) takes its place, to tune
  by ear; `RC_MUSIC_LOG=1` prints the notes with the wave ids.
- **The browser**: the built-in SoundFont as in the window; "Add SoundFont" keeps one `.sf2` of yours in the
  browser's storage (`music/`) and gives it to the runtime at each start (`wl3_soundfont`) in its place;
  MUSIC in its menu as in the window. A large SoundFont costs as much
  memory in the page.
- **Checking by ear and eye** (never commit or share the files: the game's music):
  `RC_MUSIC=instruments RC_SOUNDFONT=font.sf2 RC_WAV=/tmp/instruments.wav target/release/warioland3 --headless
  --frames 1500` and the same without `RC_MUSIC` for the original; `RC_MUSIC_MIDI=/tmp/title.mid` for the notes
  alone. The synthesizer costs about a third more of the headless run's time (some 0.1 s for 25 s of music).
- **Tests**: `cargo test -p rc-platform sf2` (cutting a made-up SoundFont: the presets, a kit's keys, the
  samples' points and loops); `cargo test -p rc-hw` (the decoder on made-up register writes: a scale, a vibrato, an arpeggio, a
  slide, an envelope, lengths, the DAC and the power, what stays the chip's); `RC_TEST_SOUNDFONT=font.sf2 cargo
  test -p rc-platform music` (the SoundFont plays the key asked for and bends it; nothing without the variable);
  over the player's dump `cargo test --release -p warioland3 --no-default-features --test music -- --ignored
  --nocapture` (the samples the same with the register tap on; no channel muted for the instruments while the chip
  sounds in it without a note read; `RC_INPUT=@file RC_MUSIC_FRAMES=19000` for `tools/first-level-input`'s
  session); `RC_WEB_SOUNDFONT=font.sf2 node tools/test-web.mjs ...` adds one in the browser and chooses MUSIC.

## Tiles as textures and packs

`tiles = plain` or `smooth` in the settings draws the picture from its tiles; `smooth` enlarges them with
OmniScale to the size they are shown at (on a 4K display 15 times; the browser at most 8). A frame smooths
what 2 ms allow; the rest is smoothed on other threads (every core but one, at most 8, on Android 4; in
the browser up to 4 web workers) and kept, when shown in more than one frame, in `tiles.cache` in the user
directory (at most 256 MiB; deleting it is safe, it is made again) or the browser's IndexedDB
(`warioland3-tiles`), so the next run reads them back. A pack is a folder in
`packs/` in the user directory, named by `pack = <folder>`:

- `<shape>.png`: replaces the tile in every colour; `<shape>_<colours>.png` only in those colours. Square,
  a multiple of 8 a side (drawn at 32), with alpha for objects.
- `font.ttf` and `glyphs.txt` with `<shape> = <character>` lines (`space` for a blank): text tiles drawn
  as glyphs of the font, in the tile's colours, each fitted into the place of the game's letter.
- `lines.txt` with `<shape> = <characters>` lines: proportional text drawn across tiles (the map's level
  names). The background is searched for areas in two colours; their ink is cut into lines (rows with
  ink) and pieces (columns with ink, letters set touching being one piece: `Th`), and a line whose every
  piece is in the table is drawn again from the font, each piece in its place (`platform/src/text.rs`;
  the shape's hash is described in the built-in `assets/packs/outline-font/lines.txt`).

`dump_tiles = true` writes every tile the game shows to `dump/<shape>_<colours>.png` (8 x 8), named as a
pack wants them: copy the ones to replace into the pack, enlarge and edit them. Dumped tiles and packs made
from them are the game's pictures: keep them out of the repository.

`RC_WINDOW_SHOT=file.png@N` saves what the window shows at frame N (checking the renderer); the frames
before it run unpaced.
`RC_INPUT` drives the window as it does a headless run (the same frames: a recorded session plays the same
in both; without input the game plays its attract demo, not the session).

The repository has a ready-made glyph table for the game's English text: copy
`assets/packs/outline-font/` to `packs/outline-font/` in the user directory, add a font of your choice as
`font.ttf` there, and set `tiles = plain` (or `smooth`) and `pack = outline-font`.

Simpler, without a pack: `font = on` (menu: ROUND FONT) draws the text from the font that comes with the
program, `assets/fonts/MPLUSRounded1c-Bold.ttf` (OFL, `LICENSES/MPLUSRounded1c.txt`), built into it. The
glyph table above is built in too (a pack's own `glyphs.txt` still wins; a pack's `font.ttf` takes the
place of the built-in font, and a pack with only `font.ttf` uses the built-in table), tiles are turned on
(plain) if they are off, and characters a font lacks (kana in a Latin font) keep the game's tile.

The shipped font is cut down to the characters of the glyph table and of `lines.txt` (about 73 KB instead of
3.5 MB); after a change to either, cut it again from the original (github.com/google/fonts, `ofl/mplusrounded1c`) with
fontTools: `pyftsubset MPLUSRounded1c-Bold.ttf --text-file=chars.txt --layout-features='' --no-hinting
--desubroutinize --name-IDs='*'`, `chars.txt` holding every character of both tables and `" ."`. The test
`the_outline_font_has_every_character_of_the_game_text` tells when it is needed.

## Wider views (M6c)

In the settings: `view = original | 16:9 | 21:9 | window` (the view's shape; `window` follows the window's as it is resized, wider or, without the touch pad, taller),
`zoom = 100 | 75 | 50` (less shows more around the picture) and `interpolate = true` (the scrolling and the
objects drawn smoothly between frames in fractions of a pixel: at 60 Hz each frame half way from the one
before, half a frame later; on a faster display with vsync a picture each refresh, one frame later). The picture stays as it
is, in the middle; at a room's left or right side the view stops at the side instead of showing bars
beyond it, the picture then off the middle (Wario stays in the view's middle as long as the room allows;
a room narrower than the view keeps the picture in the middle and the bars). Around it a level is drawn from its map, other screens continue their own background where
it fits (the title's hills and sky), else get bars. With `tiles = smooth` or a pack
the surroundings are drawn from tiles too, the same as the middle. Headless,
`RC_VIEW=256x144` (16:9) or `RC_VIEW=320x288` (zoom 50 %) gives the view, and `RC_SCREENSHOT` captures it
whole. A wider view also makes enemies and items as far beyond the screen as the view reaches, where
the game makes them 24 pixels beyond it: part of the view, no setting (`rc_platform::WIDE_OBJECTS`, a
constant; only `games/warioland3/tests/levels.rs` compares both, `RC_WIDE_OBJECTS=1`). Interpolation needs the window or the page; at 60 Hz it is checked on window captures, on a faster
display it has not been tried yet.

## Saves

`WarioLand3.json` in the user directory is the save: every value the game keeps by name, and what the
original cannot keep (`extra`: when, how often, how long). Without it the shell reads `WarioLand3.sav`, the
raw battery RAM (an emulator's or an older shell's), and saves into the JSON from then on; a JSON it cannot
read stops it with the reason, before anything is saved over it. `wl3save` shows and edits either and
converts between them (the format: [SAVES.md](SAVES.md)):

```sh
cargo run --release -p warioland3-save -- show WarioLand3.json --rom "orig/WarioLand3.gbc"
cargo run --release -p warioland3-save -- set WarioLand3.json coins=999 chest.1.blue=on night=on --rom ROM -o new.json
cargo run --release -p warioland3-save -- diff before.json after.json  # what a save changed, by name
cargo run --release -p warioland3-save -- convert WarioLand3.json emulator.sav  # for an emulator
```

## Testing

- Unit tests per crate (`cargo test --workspace`), no game data needed.
- Tests that need the dump or the test ROMs are `#[ignore]`d and read them from `orig/`:
  `cargo test --workspace -- --ignored`. `runtime/tests/tiles.rs` composes every frame from the tile layer
  and compares it with the picture (`RC_INPUT=@file RC_TILE_FRAMES=N` for a recorded session).
- `games/warioland3/tests/wide.rs`: the wider view over a run, its middle against the picture in every
  frame and the camera's interpolation against the frame before (`--no-default-features`;
  `RC_INPUT=@file RC_WIDE_FRAMES=N` with a run that plays a level, such as `tools/first-level-input`'s);
  and the view's tile layer against its pixels at the largest view (21:9, zoom 50 %).
- `games/warioland3-save/tests/in_game.rs`: a scripted run saves from the pause menu, the editor changes
  the save, a second run continues it; the game keeps every record and has the edited values.
- Difftests of every instruction form against the interpreter (random states): lifted Rust and native code
  (`cargo test -p rc-difftest`), the WebAssembly module (`node tools/difftest-wasm.mjs`).
- Frame-hash comparisons of whole runs against the interpreter: `tools/compare-runs` (a recorded session),
  the attract demo (above), the browser's module in Node (`tools/play-node.mjs`).
- `runtime/tests/tiles.rs` `smoothing_cost`: what `tiles = smooth` costs the CPU a frame over a session
  (`RC_SMOOTH_FACTOR=15`, the default, is a 4K display).
- `games/warioland3/tests/wide.rs` `tiles_cost`: what drawing the view from its tiles costs a frame as the
  window does it (the atlas, the smoothing budget, the corners), beside the game's own frame:
  `RC_INPUT=@file RC_WIDE_FRAMES=19000 cargo test --release -p warioland3 --no-default-features --test wide
  -- --ignored tiles_cost --nocapture`; `RC_BENCH_VIEW=aspect,zoom,factor` (default `2.17,100,8`, a phone),
  `RC_BENCH_FONT=1` with the outline font.
- The page in Firefox: `node tools/test-web.mjs build/site ROM`.
