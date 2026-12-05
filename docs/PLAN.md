# Plan

<img src="../tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

## Status: version 1.0.0 (2026-12-05)

The game runs natively and in the browser from the player's dump, its code lifted (Rust, Cranelift's native
code, WebAssembly) and held frame for frame to the interpreter; packages for Windows, Linux (x86-64, ARM64),
Android and the browser; widescreen, smoothing, tiles as textures, music by instruments, every one a setting,
improved by default. Open for the milestones marked 🔶 below: a playthrough by hand with traces on every
system (M4, M9), device runs of the Windows and Android packages (M7), telling effects from music (M6d),
more languages (M6e, postponed). Since 1.0.0: the Nintendo Switch as a homebrew `.nro` (M7, tried in an
emulator; a console run open). Release notes: [CHANGELOG.md](../CHANGELOG.md).

## Goals

1. **Wario Land 3 runs natively** from the player's own cartridge dump: *Wario Land 3* (Nintendo, 2000, Game
   Boy Color), the one ROM sold worldwide, `Wario Land 3 (World) (En,Ja)` ([TARGETS.md](TARGETS.md)). The
   game's code is translated ahead of time ("static recompilation") into native code; around it runs a
   replacement for the Color Game Boy's hardware. No emulator core and no interpreter on the hot path.
2. **Platforms as TechnoMageRecomp: Windows and Linux (x86-64 and ARM64), macOS, Android, iOS and the browser.**
   macOS and iOS were switched off on 2026-12-03 and on again on 2026-12-05 (decision log). The Nintendo Switch (homebrew) joined
   them (decision log, 2026-12-05). `platforms.json` lists them; the converter (CLI and page) builds a package for each.
3. **Our code is Rust only.** The recompiler, the runtime, the hardware, the platform layer, the converter and
   the lifted game code are Rust. No C, C++, assembly or Java sources in the repository; `tools/audit.sh`
   refuses them.
4. **SDL3 is the platform** (window, renderer, input, gamepads, touch, audio) on every native system, through
   its C API (`sdl3-sys`) behind a thin layer of our own (`platform/src/sdl.rs`). In the browser the page is the
   host (`web/player.js`), as in TechnoMageRecomp.
5. **Performance as good as we can make it** (section "Performance"): native code from both `rustc` and
   Cranelift, the hardware caught up lazily, idle time skipped; exact first (cycles and the deadline per
   instruction), then faster where a measurement asks for it. Measured, not assumed.
6. **Same architecture and tooling as TechnoMageRecomp**: the workspace, the manifest, the converter with CLI and
   browser page, the shell templates, CI and packaging, the audit and the hooks, the conventions.
7. **Faithful.** The game logic is the original code, frame for frame: the lifted program and the runtime's
   interpreter must produce the same pictures from the same input (the main test). Additions (scaling, colour
   correction, fast forward, gamepads, touch) are options of their own, decided one by one.
8. **The game's tiles reach the screen as textures** (the maintainer's call, section "Tiles as textures"):
   besides the plain 160×144 picture, the PPU can report for every pixel which tile, row, column and palette
   it came from, and the platform draws the frame from SDL textures of those tiles. So tiles can be replaced
   by edited ones (texture packs), enlarged by a pixel-art scaler (OmniScale), and the game's pixel font drawn from an
   outline font, at any window size, with raster effects intact. The plain picture stays the reference (on
   by default since 2026-12-04, decision log: "improved by default").

Non-goals: shipping or downloading the ROM (Nintendo's game, sold today: unlike TechnoMage there is no
abandonware download, the player brings the dump); other releases until their hashes are known; the Game Boy
link cable and the infrared port beyond what the game needs to run; save states (section "Open questions").

## Starting point

| Piece | Source | Work here |
|-------|--------|-----------|
| Workspace, conventions, audit, hooks, CI layout | TechnoMageRecomp (`f22fa90`) | taken over in M0, renamed; the audit refuses cartridge files |
| `rc-manifest` | TechnoMageRecomp | **rewritten**: ROM dumps by hash and header facts, discovery seeds as (bank, address) |
| `rc-gb` | – | **new**: cartridge header, checksums, banks |
| `rc-sm83`, `rc-discover` | – | **new**: the SM83 has nothing in common with x86; discovery must follow ROM banks (`rc-ir` stays an empty crate: decision log) |
| `rc-emit-rust`, `rc-emit-native` (Cranelift), `rc-emit-wasm` | TechnoMageRecomp's design | **new back ends on `rc-sm83`'s decoded instructions**; the blob format, targets and loading taken over |
| `rc-convert` (zip, AppImage/SquashFS, APK, Mach-O section, IPA), `rc-web` | TechnoMageRecomp | taken over in M7/M8; the templates carry SDL3 |
| runtime: bus, MBC5, scheduler, interrupts, dispatcher, interpreter | – | **new** (`rc-runtime`, `rc-abi`) |
| hardware: PPU, APU, timer (`rc-hw`); DMA/HDMA, joypad, serial (the runtime's bus) | – | **new** |
| platform | TechnoMageRecomp's Bevy layer | **new on SDL3** |
| web page, worker, player | TechnoMageRecomp | taken over in M8: no download, a file picker; a 2D canvas instead of WebGL Direct3D |

The cartridge, measured from the dump ([RESEARCH.md](RESEARCH.md)): 2 MiB in 128 banks of 16 KiB, MBC5 with
32 KiB of battery-backed RAM, CGB only (`0xC0`), entry `nop; jp 0150`, header and global checksums correct.

## Order of work

```
 M0 ─ M1 interpreter + hardware (game playable, slowly) ─ M2 find the code ─ M3 lift ─ M4 in game ─ M5 speed ─ M9
                                       └──── M6 platform polish, M6b tiles, M6c wider views (in parallel) ─┘   │
                                                                     M7 converter ─ M8 browser ─────────────┘
```

M1 comes first and is the backbone: an exact interpreter with the whole Color Game Boy around it plays the
game before a line is lifted, gives the run traces discovery needs, and is the reference every later step is
checked against (difftests, frame comparisons).

## Milestones

Status: ✅ done · 🔶 in progress · ⬜ not started

| #  | Milestone | Status | Exit criterion |
|----|-----------|--------|----------------|
| M0 | Foundation | ✅ | Plan and docs; workspace builds (stubs), also for `wasm32-unknown-unknown`; the manifest pins the dump; `recomp identify`/`info`; audit, hooks, CI; the shell opens an SDL3 window. |
| M1 | Interpreter and hardware | 🔶 | The SM83 interpreter and the whole CGB (PPU, APU, timer, MBC5, DMA/HDMA, double speed) in the runtime; the test ROMs below pass; Wario Land 3 boots and plays its first level interpreted in the SDL3 window, with sound and saving. |
| M2 | Find the code | 🔶 | `recomp discover`: a code map by (bank, address) with bank tracking, far-call and jump-table hints; together with run traces of a playthrough 100 % of executed ROM code is in the map. |
| M3 | Lift and build | ✅ | `rc-sm83` decoding and `rc_abi::ops` semantics; difftests of every instruction form against the interpreter; `rc-emit-rust` output compiles warning-free in shards; the lifted program runs the intro with the interpreter as fallback. |
| M4 | In game | 🔶 | The game plays through lifted; no interpreter fallback in ROM code during a playthrough (misses logged and seeded); scripted runs give the same frames lifted and interpreted. |
| M5 | Performance | 🔶 | The measures in "Performance" in place and measured; a frame's guest work well under a millisecond natively in release builds (to be set against M1's measurements). |
| M6 | Platform | 🔶 | SDL3: gamepads, touch, sound with rate control, full screen, scaling and colour options, the settings file, saves in the user directory; checked on Windows and Linux. Everything not original behind a setting. |
| M6b | Tiles as textures | ✅ | The PPU's tile layer and the SDL texture renderer; a frame drawn from textures equals the plain picture pixel for pixel at 1×; texture packs, the scaler and outline-font text work at any size. |
| M6c | Wider views | 🔶 | Widescreen (16:9, 21:9, the window's shape) and an optional zoom-out showing more of the level around the original picture, and frame interpolation between the game's frames; on by default since 2026-12-04, each a setting, the original 160 × 144 picture unchanged inside. |
| M6d | Music by instruments | 🔶 | Optionally the game's music played by a SoundFont's instruments from the notes the game plays (the APU's register writes and the sound engine's state); effects, voice and whatever is not understood stay the chip's; on by default with a built-in SoundFont (GeneralUser GS's instruments the map needs). |
| M6e | More languages | ⬜ | German, Spanish, Italian, French: postponed (the maintainer, 2026-12-05). How: the game's messages read from the cartridge, found on the screen and drawn over with the outline font (built once, taken out again: see the section); from where the translations come is open (nothing of them, nor of the game's text, in the repository). |
| M7 | Converter and native platforms | 🔶 | `rc-emit-native` (Cranelift); `recomp convert --system <s>` and the shell templates for Windows, Linux (x86-64, ARM64), macOS, Android, iOS, SDL3 linked statically; each package starts and plays. |
| M8 | Browser | 🔶 | `rc-emit-wasm`, the player (`warioland3-web`, `web/player.js`), the converter page (the player's file, every system of `platforms.json`); plays in Chrome and Firefox. |
| M9 | Release v1.0 | 🔶 | Version 1.0.0 set, release notes (CHANGELOG.md), the docs for players (README); open: played through on every system, the tag (`v1.0.0` starts the release workflow). |

### M0 – Foundation

- [x] Plan, architecture, research and target docs; `CLAUDE.md`, `CONTRIBUTING.md`, `README.md`
- [x] Workspace skeleton: `rc-gb`, `rc-manifest`, `rc-sm83`, `rc-ir`, `rc-discover`, `rc-emit-rust`,
      `rc-emit-native`, `rc-emit-wasm`, `rc-convert`, `rc-web`, `rc-cli`, `rc-abi`, `rc-runtime`, `rc-hw`,
      `rc-platform`, `warioland3`, `warioland3-web` (stubs that build, the browser's also for
      `wasm32-unknown-unknown`)
- [x] `rc-gb`: header, checksums, banks (tests on a synthetic image)
- [x] `games/warioland3/game.toml`: the dump by size, SHA-256, SHA-1, CRC32 and its header facts;
      `recomp identify` and `recomp info` recognise it
- [x] `rc-abi`: the `Cpu` layout (fixed offsets, tested)
- [x] `rc-platform`: the SDL3 window (streaming texture, letterbox or integer scaling, keyboard, pacing,
      full screen), the null backend; the shell shows a test picture
- [x] `tools/audit.sh` (refuses cartridge files, saves, archives, binaries, C/C++/Java sources, missing SPDX,
      home paths), `tools/hooks/` (pre-commit, commit-msg)
- [x] CI skeleton: audit, fmt/clippy/test on Linux, Windows, macOS (SDL3 built from source), the wasm crates
- [ ] CI green on GitHub (not pushed yet)
- [x] SDL3 from source, linked statically (`--features sdl-static`), builds and runs here
- [x] Icon (`tools/icons/warioland3.svg`, a yellow cap with a W and a 3, a drawing of our own: no Nintendo
      artwork), used by the AppImage and the page
- [x] `CMakeLists.txt` + `.vscode/` as the optional IDE front end (as TechnoMageRecomp): cargo underneath,
      the default target lifts again when the dump, the manifest, the seeds or the recompiler changed
      (48 s from nothing here), `run`, `run-headless`, `wl3save`, the checks as CTest tests, launch
      configurations for gdb and the Visual Studio debugger

### M1 – Interpreter and hardware

- [x] `rc-sm83::decode`: the 512 opcodes (with `CB`), lengths, operands, cycle counts, control flow;
      shared with discovery, checked against the interpreter's table; `recomp disasm` for looking
- [x] `rc-runtime::interp`: the SM83 by machine cycle where it matters (memory accesses at their cycle in the
      instruction), `halt` (and its bug), `stop` (speed switch), `ei` delay, `daa`; its cycle table checked
      against it
- [x] `bus`: page tables, OAM, I/O, HRAM, the echo area, CGB WRAM banks (SVBK), VRAM banks (VBK)
- [x] MBC5: ROM bank low/high, RAM bank and enable; battery RAM saved when the game disables RAM, a second
      after a write, and on exit (as `WarioLand3.json`; `WarioLand3.sav`, the raw 32 KiB, read when there is
      no JSON)
- [x] Clock and interrupts: machine cycles and dots, double speed, the next event's deadline, IE/IF/IME,
      `halt` skipping
- [x] `rc-hw::ppu`: modes and timing (mode 3 length by scroll and objects), STAT and LYC interrupts,
      BG/window/objects with CGB attributes and priorities, palettes (BCPS/BCPD/OCPS/OCPD), OPRI;
      a line drawn as mode 3 ends, writes inside mode 3 drawn from their place on; `cgb-acid2` pixel-exact
- [x] PPU details from mooneye: mode 3 from dot 84, VBlank's early mode-2 STAT interrupt, the first line after
      switching on, the LY=LYC bit kept while off, OAM refused in modes 2–3; accesses at the start of their
      cycle (docs/RESEARCH.md)
- [x] PPU details: mode 3's length with objects and the window as the Pan Docs give it, its base to the
      dot (all 105 cases of `intr_2_mode0_timing_sprites` pass); the LY=153 quirk (LY reads 0 four dots
      into the last line, LYC compares with that); VRAM refused to the CPU in mode 3 (its pages leave the
      page tables while mode 3 lasts, so the cost is nil). The game's pictures: the first level the same,
      5 of the attract demo's 30 000 frames differ (transition frames, a write landing a few dots
      elsewhere)
- [x] OAM DMA (the bytes at once, OAM held from the CPU for a start cycle and 160 more), general and HBlank
      HDMA (CPU stalled for its cycles)
- [x] `timer` (closed form), joypad (and its interrupt), `serial` (no partner), KEY1, the undocumented
      `FF72..FF77`
- [x] `apu`: four channels, frame sequencer, wave RAM, PCM12/PCM34, NR52; each sample the average over its
      period, a high-pass filter; `cgb_sound` 8 of 12 (03, 05, 09, 12 open)
- [x] Test ROMs (fetched by `tools/test-roms`, pinned by hash, never committed): Blargg's `cpu_instrs`,
      `instr_timing`, `mem_timing`, `halt_bug`, `cgb_sound`; `cgb-acid2`; as ignored tests
      (`cargo test -p rc-runtime -- --ignored`)
- [x] mooneye-test-suite (fetched by `tools/test-roms`): 61 of the 67 for a CGB pass; the 6 open ones pinned
      in the test with their reasons (5 are DMG compatibility mode, which the machine never enters)
- [x] The game boots and runs its intro interpreted, in the SDL3 window with sound
- [x] Through the intro, the temple and the map into the first level by scripted input: walking,
      jumping, scrolling, enemies; the game saves (and says so)
- [ ] Played by hand; a saved game loaded
- [x] Scripted runs: `RC_INPUT` (buttons at frames), `RC_FRAMES`, `RC_SCREENSHOT` (PNG)
- [x] A frame hash log (`RC_FRAMEHASH`); two runs with the same input give the same hashes
- [x] Debugging: `RC_TRACE=pc` (the hottest addresses), `RC_WATCH` (memory over frames)
- [x] `RC_TRACE=code`: every (bank, address) the interpreter executes, call targets, `jp hl` targets and
      returns that do not go to their call (a shadow stack that follows the guest SP), written to `traces/`

### M2 – Find the code

- [x] Recursive descent from `0x0100`, the vectors, the seeds and everything the traces saw, bank 0 and
      banked code kept apart: code is keyed by (bank, address); executed instructions placed first, so a
      path through data can never claim their bytes
- [x] The mapped bank as a set of possible banks in bank-0 code: constant writes, the bank shadow variable
      (manifest `bank_shadow`), and for every bank-0 routine a summary of the bank it leaves mapped
      (its caller's, fixed ones or unknown; `push af`/`pop af` and the stack depth followed, so restoring
      trampolines and returns past the caller come out right)
- [x] Jump tables: dispatchers with an inline table (manifest `inline_tables`: `rst $28`), read until known
      code, an impossible target or their first target, and made again shorter where code turns out to
      start inside one; `jp hl` targets from the traces. No inline arguments
      after calls (no return in the traces goes anywhere but to its call)
- [x] Run traces folded in (`recomp discover --trace traces/*.txt`)
- [x] Bank-0 code that calls banked addresses with the bank its caller left (callbacks): the caller's bank
      is carried into it; sites with no known bank kept as dynamic (none left with the first trace)
- [ ] Traces of a whole playthrough (by hand, `RC_TRACE=code`), and the seeds the manifest needs (so far:
      the intro and the first level by script, and the attract demo; see M4)
- [x] Code executed from RAM identified: transfers into RAM and RAM code the traces ran, listed
- [x] RAM routines: the interpreter runs them (about 150 instructions a frame in a level, a few
      microseconds); the OAM DMA routine's countdown is skipped whole (below, M5)
- [x] Coverage report per bank (code found, code executed, entries, dynamic sites) and `codemap.json`,
      deterministic (a test); every problem reported with where the path came from

### M3 – Lift and build

- [x] Semantics: `rc-emit-rust` writes each decoded instruction (`rc-sm83`) as calls to `rc_abi::ops`, which
      mirror the interpreter cycle for cycle; no IR between them (decision log)
- [x] Difftests (`runtime/difftest`): every instruction form (the 245 opcodes and 256 `CB` ones) lifted and
      interpreted from 40 random states each; registers, flags, cycles, the deadline and memory agree. A
      bug planted in one operation is caught (checked by hand)
- [x] `rc-emit-rust`: a function per entry owning what it reaches, blocks as `loop { match }`, every block
      start enterable and in the dispatch table; eight shard crates by bank, balanced by size
- [x] `games/warioland3` includes `generated/` when present (`build.rs`); without it the shell runs the
      interpreter (`RC_NO_GENERATED`, CI); a build warns when `game.toml` changed since the lift
- [x] The runtime runs it: one service at instruction boundaries for both (interrupts at the same
      instruction), calls as host calls with a return check, everything else through the dispatcher,
      the interpreter where nothing is lifted (`RC_MODE`, `RC_TRACE=misses`)
- [x] The lifted program runs the intro, the temple, the map and the first level with **the same frame
      hashes as the interpreter** (12 600 and 18 400 frames of scripted input); no ROM instruction
      interpreted, only RAM code

### M4 – In game

- [ ] A playthrough lifted, misses logged (`RC_TRACE=misses`) and seeded until there are none in ROM code
- [x] Frame-hash comparison lifted against interpreted over long scripted runs: identical so far
- [x] The attract demo (no input: the game plays scenes by itself, inside a framed screen) traced and seeded: 217 new entries,
      the code map from 63 265 to 71 384 instructions; 30 000 frames of it without interpreted ROM code,
      the same frames from the interpreter, lifted Rust, Cranelift's code and the WebAssembly module
- [x] Sessions recorded (`RC_RECORD`, the buttons of every frame) and replayed headless (`RC_INPUT=@file`)
      identically; `tools/compare-runs` replays one on both and compares the frames
- [ ] The same comparison over a whole playthrough's recording (by hand)
- [x] Saving and loading (battery RAM): the save format found (docs/SAVES.md); "save" in the pause menu,
      the save on the map, CONTINUE, the day/night switch on leaving a level, all by script and in a test
      (`games/warioland3-save/tests/in_game.rs`)
- [x] A save editor, `wl3save` (`games/warioland3-save`): every record and copy, the sums as the game makes
      and checks them, the progress by name (coins, treasures by level and chest, best times, golf,
      musical coins, night, the game beaten, language, level), every byte raw; an edited save loads in the
      game with its values (the in-game test)
- [x] The JSON save (`WarioLand3.json`, docs/SAVES.md), window and browser: every value by name (version 2:
      the level too, each object slot, the map by rows; open bytes in named places), `extra` for what the original cannot keep; the raw `.sav` still read, never
      written; the game's memory after loading the same either way (the in-game test), the page's save in
      Firefox (`tools/test-web.mjs`); `wl3save` reads both and converts
- [ ] The other game modes by hand (music box, the ending; a whole playthrough)

### M5 – Performance

- [x] Measuring: headless runs report frames a second, `RC_PROFILE` splits a frame's time (PPU, APU, host,
      the rest); numbers per change in `docs/RESEARCH.md`
- [x] I/O accesses catch the hardware up only when an event fell due (half the catch-ups), the PPU draws a
      tile row at once: 90 µs a frame, 0.5 % of real time here; pictures unchanged
- [ ] Per-block cycle batching and deadline checks, constant addresses resolved at lift time, polling loops
      skipped (exactly: whole iterations): left until a slower target (the browser, a phone) needs them
- [x] RAM routines: measured (`RC_TRACE=misses` lists them): 0xFFEC's countdown in the OAM DMA routine
      is 40 % of the interpreted instructions, 0xFF80's ten-instruction routine about 6 calls a frame,
      the rest in 0xC200. The countdown runs whole at once when no event falls inside it (exact, a unit
      test; the frames the same); whole native stand-ins do not pay off (all RAM code is under 3 % of a
      frame's time)

### M6 – Platform

- [x] Settings file `WarioLand3Recomp.cfg` in the user directory (`rc_platform::settings`): written with the
      defaults and explanations on the first start; scale, full screen, integer scaling, vsync, colours,
      frame blending, volume, gamepad layout, touch, key bindings; the command line over it
- [x] Gamepads (SDL3's gamepad API and its mapping database, hot plug): d-pad and left stick, A and B by
      position (as on the Game Boy) or by an Xbox pad's labels, Start, Select (Back), the right trigger
      for fast forward
- [x] Touch: a pad (eight directions) and A, B, Select, Start drawn translucent over the picture once a
      finger touches the screen (`touch = auto`), or always, or never; the layout and hit test in
      `rc_platform::touch` (tested), which the page's player mirrors in `web/player.js`
- [x] Sound: the stream's playback rate follows the queue (three frames' worth, at most one percent off),
      so pacing by the display and the Game Boy's clock never drift apart; volume
- [x] Pacing by vsync when the display runs at 58.5 to 61.5 Hz, else by the clock; fast forward (Tab, the
      right trigger)
- [x] Picture: aspect-kept or whole multiples (the rectangle computed here, so overlays may use the bars),
      colour correction (`colors = lcd`), frame blending
- [x] Rumble (`rumble`, on by default): the game module watches the game's sound effects being asked
      for (`rc_runtime::bus::CallWatch`: the MBC write that maps the sound engine's bank, with the stub's
      return address on the stack; seen the same by the interpreter, lifted Rust and native code over a
      session) and rumbles on those that hit hard (`games/warioland3/src/rumble.rs`: a ground pound
      landing, an attack hitting an enemy, Wario hurt, stung or shocked, a block smashed, a jump onto an
      enemy, a music coin; not a charge's start, only what it hits); pulses from Wario's state in WRAM
      while he burns (two a quarter second), is stung (a buzz) or flashes from a shock (a twitch each),
      a jolt as his form changes and a light one as he is himself again; a gamepad's two motors (SDL, the browser's `vibrationActuator`), else on a touch
      screen the phone's vibrator (SDL's haptics, `navigator.vibrate`); not while fast forward runs or the
      menu is open
- [x] Rewind (`rewind`, off by default): while R, the left trigger or the on-screen button in the top left
      corner is held, the game goes back a frame each frame (`rc_runtime::rewind`: the machine's state at
      every frame's end, the memory as differences between frames, about 1.9 KiB a frame, 16 MiB: some two
      minutes). Going back puts the state two frames before back and runs one frame from it, so each frame
      shown is the game's own (over a session the 300 frames shown going back are the 300 before, hash for
      hash, from the interpreter, lifted Rust and native code); silent, no rumble, no saving while it runs;
      the cartridge RAM saved again afterwards when it went back before a save. The browser the same
      (`wl3_frame`'s flags)
- [ ] Gamepads, touch, rumble, rewind, vsync pacing and the sound's rate control tried by hand on devices (none here)
- [x] An in-game overlay menu for the settings (`rc_platform::menu`, F1 or Back + Start; on a touch screen
      the on-screen pad's menu button (top right, as TechnoMageRecomp's) or Start + Select, the pad drawn
      over the menu and working it; Android's back button): the file's
      settings with their values, a pixel font of our own, changes at once where the window can make them
      (size, full screen, view, zoom, volume, pad, touch, blending, smooth scrolling), vsync, colours and
      tiles at the next start; saved to the file. Checked on a window capture; keys and gamepad by hand
      still to do
- [x] The menu scrolls (16 lines in sight, a bar at the right edge; a unit test); `show_fps`, the game's
      frames a second in the top left corner, in the window (the menu's letters) and the browser
      (`tools/test-web.mjs` reads it); checked on window captures
- [ ] Windows, Linux and macOS checked by hand
- [x] Everything that is not the original behind a setting (README, "The original, or improved"; since
      2026-12-04 improved by default: smooth tiles, round font, smooth scroll, the window's view, no sprite
      limit): `fast_forward` and `menu` added (on by default; neither changes the game), the browser
      player's fast forward a switch in its bar

### M6b – Tiles as textures

- [x] PPU tile layer (`rc_hw::tiles`, `Ppu::set_tile_layer`): per pixel the background's or window's tile and
      texel (after flipping) and the object's over it; tiles identified by their 16 bytes and four colours;
      recorded only when switched on
- [x] Quads (`rc_platform::tiles::quads`): runs on a line from one tile row, extended over the following
      lines a texel row on; a still screen is a few hundred, raster effects cost runs, never wrong pixels
- [x] The reference compositor equals the PPU's picture at one texel a pixel: in a unit test (flips, a
      scroll change inside a line, objects) and on the game, every frame of the recorded session through
      the first level (`runtime/tests/tiles.rs`, 18 400 frames)
- [x] SDL renderer: an atlas texture (slots of 8 × the factor, up to 64 a row, up to 4096²), textures made once per tile, the frame
      as indexed quads through `SDL_RenderGeometry`; `tiles = plain` gives the window the same pixels as
      the plain picture (compared on a window capture, `RC_WINDOW_SHOT`)
- [x] `tiles = smooth`: OmniScale (ported from SameBoy, Expat licence; `platform/src/omniscale.rs`) at the
      factor the picture is shown at (a screen pixel's size, rounded up, 2 to 16: on a 4K display 15), so
      nothing is enlarged after; the textures and the atlas follow the window's size. Replaced the first
      scaler (an xBR-like 4× with sharpening from TechnoMageRecomp), which looked pixelated on 4K
- [x] Packs: `packs/<name>/<shape>_<colours>.png` or `<shape>.png` (square, a multiple of 8, with alpha);
      `dump_tiles` writes every new tile for making them; checked end to end
- [x] Outline font: `font.ttf` and `glyphs.txt` (`<shape> = <character>`) in a pack draw text tiles as
      glyphs (ab_glyph, Rust), in the tile's colours
- [x] A glyph table for the game's own font, English: `assets/packs/outline-font/glyphs.txt` (72 shapes:
      letters, digits, signs; made from a VRAM sheet, `research_font_sheet`), with any outline font as
      `font.ttf`; checked on a window capture. The glyph's colours: the background is the tile's most used
      colour (this font draws its letters in colour 0)
- [x] Setting `font` (on/off, menu ROUND FONT): the game's text from the outline font that comes with the
      program, M PLUS Rounded 1c Bold (OFL), cut down to the tables' characters (73 KB, built in); the
      glyph table built in, tiles turned on, characters a font lacks keep the game's tile. Each glyph
      fills the game's letter's ink box in its cell (stretched at most a third beyond its proportions),
      so the text keeps the game's size and spacing; set by the font's em it looked far apart
- [x] The map's level names (a proportional font, letters across tiles) from the outline font too: a
      table of the font's pieces (`assets/packs/outline-font/lines.txt`, 61 shapes read from the 26
      English names), lines found in two-colour areas and drawn again when every piece is known
      (`rc_platform::text`, about 0.1–0.3 ms a frame); exact glyph bounds, so letters across two tiles
      meet to the pixel; a wide letter in a narrow place stretched up to twice and set on the floor. The
      table's comma and full stop were mixed up: 168b71 is the comma (by its pixels), the shape listed as
      the comma is the language menu's "(" (taken out); the full stop's shape is **(open)**
- [x] The Japanese part of the table: hiragana, katakana, their signs (163 shapes; a map name drawn with
      a CJK font, the language set with the save editor). Kanji are left out: the game loads them per
      text, so no sheet holds them all
- [x] No seams inside tiles either: a quad showing part of a tile (an object's transparent pixels split
      its tiles into runs) gets its whole tile's patch, so Wario is smoothed as one; the quads' texture
      coordinates sit half an atlas texel inside their slot, so sampling never reaches a neighbour's
      texture (1-pixel lines of another tile's colours in the window, at large factors)
- [x] Seams: whole tiles are smoothed with two texels of their surroundings in their layer (exactly the
      whole picture smoothed at once, a test holds it), cached by tile and surroundings; a quarter's case
      decided once, not per pixel; many at once on threads; the atlas gives up only slots the last two
      frames did not draw. At 15× (4K) about 0.85 ms a frame on average over the recorded session, at
      most 27 ms on a frame where the whole screen is new; at 8× 0.6 ms and 16 ms
      (`runtime/tests/tiles.rs`, `smoothing_cost`, `RC_SMOOTH_FACTOR`). The browser smooths on one
      thread and stops at 8×
- [x] Smoothing on a phone (40–60 frames a second on a fast phone with `tiles = smooth`): measured
      over the first level at a phone's view (`games/warioland3/tests/wide.rs`, `tiles_cost`: 19.5:9, 8×,
      the atlas as the window uses it). A smoothed texture costs about 0.1 ms, and a fade gives every
      tile new colours each step (40 000 tile looks in the run), so whole screens were smoothed in one
      frame. Now a frame smooths what 2 ms allow at the cost measured (12 a frame in the browser); the
      rest is drawn next frames, the plain picture under the tiles showing meanwhile. Tiles cut by the
      view's edge are smoothed with their own texels beyond it (one texture wherever the edge cuts them),
      patches are hashed without copies, the quads found by one walk through two lines (no hash map a
      line), the map's text looked for again only when the background changed, the atlas has 4 096
      slots at 8× (fewer textures made again), and the window and the page prepare a frame's quads once,
      not for each picture between two frames. Here: drawing a frame from tiles 1.27 ms → 0.64 ms on
      average, 99 % under 3.1 ms (was 7.8), the worst 7.8 ms (was 21.6), 58 000 textures made instead of
      143 000; with the outline font 1.68 ms → 0.69 ms. **Untested on the phone**
- [x] Developer menu: GO TO a boss (all 10: N1, N4, N6, W1, W2, W3, W4, S1, E1 twice) or the LAST BOSS
      (the clown, stage 0xC8 from the map), the fight's room entered through its door as the game does
      (the level sent to its door steps with Wario's place in the room while it fades in), then Wario
      put where the fight is: lifted out of the pipe some doors leave him in, or set beside the boss
      (docs/RESEARCH.md "Rooms and doors"); `RC_TELEPORT=bossK@N`, `final@N`. E1's swamp
      boss is ridden to (Wario at the door beside the turtle: right onto it, then up the lattice
      where it stops). **(open)**: in N1 the door's pipe leaves Wario below the arena, out of the picture while the camera
      shows the boss (the game's rise out of the pipe is not reproduced)
- [x] The Japanese map names from the outline font: their pictures (bank 36) are read as cells on a
      fixed 8-pixel pitch where a group of a line is not proportional pieces (the code and the name
      are groups apart), each cell keyed in `lines.txt` (89 shapes of 86 characters, matched against
      a CJK font's renderings and checked by the names' meanings); a third colour used by a few
      pixels of a tile (their curves softened) counts as background. Every name of both languages
      read (`games/warioland3/tests/names.rs`); the shipped font cut again with those kanji (73 KB)
- [x] W3's stilts at the view's edge (the maintainer: parts of them flickering): a stilt is a pole of
      background tiles under an object (its cap and the pole's top), and objects were made only as
      their place came into the view, so the pole showed without its cap for a few frames; now
      made up to 103 pixels beyond the screen (the game keeps them to 111), so the sprites reaching
      16 pixels beyond their place show with the pole
- [x] A screen continued from its own background keeps a side that fitted for 8 frames more
      (`FIT_HOLD`): the golf's choice of courses rewrites the map beside the screen as it scrolls,
      and each press of left or right showed black bars for a few frames
- [x] Setting `language` (menu LANGUAGE: GAME, ENGLISH, JAPANESE): the game module sets WRAM 0xCA46
      each frame when one is chosen (`Surroundings::language`), so it applies at once, in the window
      and the browser, and the save keeps it once written; headless runs leave the game's own
- [x] The developer menu's SET COINS and 100% SAVE (every treasure, all musical coins, the game
      beaten): made by `wl3save` in the battery RAM and written into WRAM at once; checked on the map
      after a new start (all ways open, 100 treasures, 999 coins)
- [x] The developer menu's GO TO with the level's name (read from the cartridge's map pictures with
      the outline font's table, nothing of the game's text in the project; cut to the line) and the
      mini-golf as a target (the map switched to mode 0x0A, docs/RESEARCH.md "The game's modes"), in
      the window and the browser
- [x] Clean transitions (the maintainer: darker squares, a 4:3 box at doors): the texture standing in
      for a fade's step showed the step before's colours, so tiles not yet smoothed were squares of
      another shade across the fade; now it is recoloured (each channel mapped through the two
      colour sets, between them in proportion) to the step's own colours, within six levels a channel
      (`recolour` in `atlas.rs`). Bars where the view has no world (beside a room narrower than the
      view, as the temple's) were black while the picture faded to white, a 4:3 box; they now take
      the colour black has in the picture (its darkest colour, when grey) and fade with it
- [x] Smoothing in the background, a fade's step stood in for, the textures kept (2026-12-04): what a
      frame's 2 ms leave goes to worker threads (the page: web workers) and comes back a frame or so
      later; a texture of the same shape in colours within three of the CGB's 32 levels stands in until
      then (a fade no longer shows plain tiles); what is shown in more than one frame is kept on disk.
      The first level in the window (16:9, factor 6, offscreen): the cache holds 17 600 textures in
      5.3 MB after the first run (keeping every texture made: 92 700 in 27 MB, mostly a fade's steps),
      and the second run takes 33 s of CPU instead of 41 s. In Firefox four workers did 267 jobs in
      three seconds, none dropped.
- [x] The wider view drawn a cell at a time: the map's cell, its decoded row and the layer's tile
      number are looked up once for the 8 pixels of a line it covers, not for each (the game's frame
      with a phone's view 1.03 ms → 0.59 ms here, the view's part 0.55 → 0.12)

### M6c – Wider views

As [sml2-rs](https://github.com/patricksmill/sml2-rs) does for Super Mario Land 2 (widescreen 16:9 / 21:9 /
window, camera zoom, "motion smoothing"), with what a recompilation on emulated hardware allows. The view,
the output scale and the interpolation are separate settings (on by default since 2026-12-04); with them off
the picture is the original's, pixel for pixel. The original 160 × 144 picture stays as it is in the middle
of a wider one; the game's state is never changed for the view, except by the opt-in below.

- [x] Research, first level (docs/RESEARCH.md): the BG map a ring filled 2–3 columns ahead; the whole
      level's block map in cartridge RAM (256 blocks a row from SRAM 0x2000); block to tiles and attributes
      in WRAM (0xC600, bank 3's 0xD300); the world position from SCX/SCY and the block map; no HUD
- [x] All 25 levels use the first's layout: entered from the map with the level set by the save editor and
      walked through, the place is found in 99.6–100 % of the frames (`tests/levels.rs`). It found a bug:
      the map is level area 1 only (48 rows), the rest of the RAM a backup a pause-menu save leaves
      there, which made the place ambiguous after any such save
- [ ] Research still open: the map screen, the temple, bonus games (bars there now); the objects' table;
      changes to the block map while playing
- [x] The wider view (`rc_hw::wide`): the picture as it is in the middle, around it the world's cells
      from a game's `Surroundings` (tiles, palettes and colour correction the PPU's), objects that cross
      the screen's edge drawn on (not those wholly off screen: games park unused ones there), bars where
      there is no map; the host asks for it (`Host::view`), the window draws it (`RC_VIEW=WxH` headless)
- [x] Wario Land 3's surroundings (`games/warioland3/src/wide.rs`): the level's block map in cartridge
      RAM through the block tables in WRAM; the world position checked against 25 cells of the screen
      each frame (found in every level frame of the recorded session); bars on screens without a level
- [x] Settings `view = original | 16:9 | 21:9 | window` and `zoom = 100 | 75 | 50`
- [x] Screens without a map (the title, menus, cutscenes) continued from their own background, part of
      the wider view (no setting of its own, the maintainer's call): to the sides the BG map, which
      wraps at 256 pixels (the title's hills run on), where its columns beside the screen show cells
      the same row on screen has (80 % of four columns; the temple's map holds other things there: bars),
      above and below the cell the screen's top and bottom row show most (sky, ground)
- [x] Raster effects followed: the PPU keeps each line's scroll (SCX as it began and ended, SCY), and the
      view continues each line with its own (the intro's sky, hills and forest scroll at their own
      speeds while the plane crashes: no more steps at the picture's edge)
- [x] Objects coming in: on screens without a map OAM's places are the hardware's, so objects wholly beside
      the screen at its height are drawn too (the intro's plane and clouds no longer pop in at the
      picture's edge); not those at OAM's y 0 or x 0, where games park them (or x wraps). In levels the
      game module draws objects beyond the screen from the game's table (OAM's x is 8 bits there)
- [x] Objects followed beside the screen (screens without a map): each object's place carried on by
      the step OAM's 8-bit x took, so a cloud leaving to the right leaves (it stood at the edge) and,
      once out of the view, comes in from the left (it popped up there), as a whole object (the
      parts near each other moving alike) and only when all of it is out: the plane the game removes
      while a part still shows never jumps to the left; an object the game stops beside
      the screen after moving drifts on at its speed (the title's clouds) and never comes back on the
      other side (the screen would not show it there: it vanished at the picture's edge); one first seen there is
      where the hardware has it (the plane waiting to the right). Objects are matched by tile and
      nearness when the game moves them between OAM's slots
- [x] The story after "New Game" (the forest, the cave, the music box, the temple's talk) stays 4:3 between
      bars, as the maintainer asked (continued it looked wrong): the game module says so
      (`Surroundings::original_only`, the scene state at 0xC09C being 19)
- [x] Frames run on: the map's orange checks and the green ones around the attract demo's lesson fill
      the whole view (any width, and above and below when zoomed out) instead of bars. The game module
      names the texture's tiles by shape (`Surroundings::frame_texture`; the tiles at the picture's
      edge carry its border line); beyond the screen each cell takes the nearest texture cell of the
      same row and column parity (a two-tile check runs on), else of the same row parity
- [x] The view's size changed on the fly (a phone turned from portrait, the menu's VIEW and ZOOM): the
      intro checked headless (`RC_VIEW=WxH@N`, `RC_VIEW_BEFORE`) turned every 10 frames, at 16:9,
      20:9 and zoomed out, from the screen's size and from portrait with the interpolation margin:
      pixel for pixel the run that was wide from the start. Objects beside the screen start to be
      followed anew at the new size; carried over from a narrower view they came out worse (that
      view's choices of sides), so the view is made anew. **(open)**: a misplaced cloud seen on an
      Android phone after turning, not reproduced headless (interpolation at 90/120 Hz?)
- [x] A blank screen (off while the game starts or between scenes, or one colour) without a map fills the
      whole view in its colour: no white 4:3 box between black bars before the intro
- [x] Nothing drawn on the bars: objects across the edge and the game's objects beyond it stop where
      the view has no world (room bounds, beside the window, screens without a map), in the picture
      and in the tile layer, so no textures there either
- [x] The tile layer as wide as the view, so smoothing and packs reach the surroundings: `draw_wide`
      records one for the whole view (`Wide::tiles`: the screen's in the middle, the world's cells and
      the objects past the edge around it, none on bars), the window draws it over all of the view;
      held to the view's pixels in every frame of a run (`tests/wide.rs`), at 21:9 and zoom 50 % at
      most 1 335 textures a frame and 1 462 in two (the atlas has 4 096 slots); window captures checked
      by eye (plain and smooth)
- [x] Below a level's floor, past a room's edges: the room's bounds are the camera's (WRAM 0xC0B6–0xC0BA,
      set as a room is entered), and beyond them the view has bars, as the game never shows that part of
      the map (below a floor the same row again); a new room brings its bounds. Where the window shows
      (a status bar) the world does not go on beside or below it (`rc_hw::wide`, a unit test)
- [x] The objects beyond the screen drawn from the game's object table (`games/warioland3/src/wide.rs`,
      `Surroundings::sprites`, `rc_hw::wide::Sprite`): every object the game keeps, with its frame
      from the ROM, at its place as of the frame before (as the picture shows it); hidden ones not. In
      all 25 levels every sprite of an object the game draws is in OAM where it is computed
      (`tests/levels.rs`, about 560 000 sprites). Objects behind the camera now show up to 92 pixels,
      alive; those ahead from 24 pixels beyond the screen, where the game makes them
- [x] A gameplay change (as sml2-rs), part of the wider view (no setting since 2026-12-03, the maintainer's
      call: `rc_platform::WIDE_OBJECTS`, a constant, keeps it apart in the code): objects
      made as far beyond the screen as the view reaches (at most 103 pixels to the sides and below, 76
      above, inside the game's window where it keeps them), as the game makes them (docs/RESEARCH.md),
      by the game module between frames while the game waits (`Surroundings::objects_for_view`); a block
      only as it comes into reach, as the game's columns; two slots left to the game. A slot made so is
      the slot the game makes, byte for byte; all 25 levels walked with it (`RC_WIDE_OBJECTS=1
      tests/levels.rs`: 1 to 44 objects made early a level, the game's objects still where OAM has them)
- [x] Setting `interpolate`; the camera's motion interpolated: with vsync and a display above 70 Hz the
      view carries an 8-pixel margin and the world position, and a small step of the camera is drawn over
      the frame's time, a picture each refresh, one frame behind (screens without a map, jumps and fast
      forward as they are); the game runs at its own 59.73 Hz. **Untested on a display faster than 60 Hz**
      (none here); the window says at start whether it interpolates
- [x] Objects interpolated too (by OAM slot, only where the step is small and the tile the same): the
      PPU records the background under the objects when asked (`rc_hw::objects`), the window composes
      the middle again each refresh with every object between its last and its new place. Composed
      unmoved it is the picture in every frame of the first-level run and the attract demo
      (`runtime/tests/objects.rs`, `tests/wide.rs`); objects moved on the screen in 3 990 of the run's
      frames. **Untested on a fast display**, as the camera's
- [x] Smoothing at 60 Hz and in fractions of a pixel (the maintainer: smooth scroll did nothing on a phone
      or in the browser at 60 Hz, and sprites should move smoothly too): with one picture a frame, each
      is drawn half way from the frame before (half a frame later), so a step of 1 and 2 in turn shows as
      1.5 each and one pixel every other frame (the first level's enemies) as half a pixel each. Objects
      are placed in fractions of a pixel: the screen composed four times finer
      (`Objects::compose_scaled`, a unit test; unmoved it is the picture, the whole-run test), or with
      tiles as textures each object's quads moved by its offset (`Atlas::corners_moved`; the OAM index in
      the object layer, `pack_object`). Each object moves relative to the view (its step plus the
      camera's, `view_steps`; before, the view's move came on top of the object's own). An object keeps
      its step when its tile changes (a walk's frames; held to the same tile a fifth of the moves lost
      it): the jerk of the objects' motion in three stretches of the run (the sum of their changes of
      step) falls to about half the raw motion's, against 10–15 % with the old rule. Window captures
      with tiles off and plain checked. Since 2026-12-04 the entries of one object of the game move as
      one (`Anchors`, `Surroundings::anchors`): Wario's 6–8 entries change order with his animation
      frame, and matched by index his parts got another part's step in 11.6 % of the frames he moved
      (5.6 % torn apart, and 8-pixel slides while he stood); now each entry takes its group's step in
      the world (Wario's place, an object's from its slot), which is the entry's own move in 99.2 % of
      30 900 cases in the first level (`the_view_keeps_the_picture_…`; the rest a pixel or two the
      game puts on top)
- [x] Fast displays reached (the maintainer: a 120 Hz phone and the browser ran at 60): Android keeps an
      app at 60 Hz unless it asks, so with smoothing on the window asks for 120 Hz
      (`ANativeWindow_setFrameRate` from libandroid, Android 11 on; again when the surface is new; from
      Android 12 with the change strategy "always", since the default, only where seamless, left a phone at 60). SDL
      reports Android's rate only when the surface changes, so the window measures the display itself
      from presents that follow each other directly and takes the measured rate (else vsync at 120 Hz
      taken for 60 would run the game twice as fast). `show_fps` shows the pictures a second beside the
      game's frames (the game itself stays at 59.73). The browser chooses the page's rate; the page
      follows it. Type-checked and linted for Android; **untested on a phone** (no NDK here)
- [x] The middle of the view is the picture itself (copied, a unit test in `rc_hw::wide`); headless
      captures (`RC_VIEW`) of the first level checked by eye at 16:9 and zoom 50 %
- [x] Tests over a whole run (`games/warioland3/tests/wide.rs`, a 16:9 view with the margin): the middle
      equals the plain picture in every frame; the camera's step and the offset are shared with the
      window (`rc_hw::wide::camera_step`, `step_offset`), at t = 1 the frame itself, at t = 0 the frame
      before (99 % of the pixels shown alike over `tools/first-level-input`: 19 000 frames, 5 450 in the
      level, 1 257 steps; the rest is what moved)

### M6d – Music played again by instruments (in progress)

The game's music, its notes read as the game plays them, played by a SoundFont's instruments instead of the
Color Game Boy's four channels: a setting (`music = original | instruments`, off: the original), the APU stays
the reference and plays whatever is not understood. Sound effects and Wario's voice stay the chip's.

**How it works, in layers** (generic where the hardware tells, game-specific where it does not):

1. **Capture (`rc-hw`, generic).** The APU records its register writes with their cycle when asked (an event
   tap, nothing when off): NR10–NR44 per channel, wave RAM, NR50 (master volume), NR51 (panning), NR52
   (power). Each write is already a point in time the samples are made from, so events land on the sample
   they belong to.
2. **Notes from the hardware (generic decoder).** Per channel a timeline: a trigger (NRx4 bit 7) starts a note;
   its pitch from the 11-bit frequency (squares 131 072 / (2048 − x) Hz, wave 65 536 / (2048 − x) Hz), as a
   MIDI note and cents; a change of frequency without a trigger is a bend (vibrato, a slide) below a
   threshold and a new note above it; the same two or three pitches changing every frame an arpeggio, kept
   as a chord. Loudness from the envelope (NRx2: start volume, direction, pace) and NR50; a note ends when
   its envelope reaches 0, its DAC is switched off (NRx2's top five bits 0), its length runs out, NR52 cuts
   the power, or the channel is triggered again. The timbre class from the duty (12.5, 25, 50, 75 %), the
   wave channel's 32 samples (their harmonics) and the noise's NR43 (clock, width: a kick, a snare, a hat).
   Panning from NR51.
3. **Notes from the game (`games/warioland3`).** The register level guesses where the sound engine (bank
   0x0C) knows: which song plays, each channel's note before it became a frequency, its instrument, the
   tempo, and whether a channel plays music or an effect at the moment (an effect takes a channel over for
   a while). Found as Wario's place was, by searching WRAM for what follows the registers (docs/RESEARCH.md,
   "The sound engine", **(open)**). With it the mapping is per song and instrument, and effects are never
   played as music.
4. **Instruments (a map per game, a file).** For each song and instrument (else each timbre class): a
   General MIDI program or a SoundFont preset, an octave shift, a loudness curve, the drum for a noise
   setting (General MIDI channel 10). A default map by timbre (12.5 % reed, 25 % square lead, 50 % flute or
   organ, the wave channel by its shape: bass, strings, a pad), and per song in
   `assets/music/warioland3.toml` (ours, no game data: ids and program numbers), to be tuned by ear; a pack
   may bring its own map and SoundFont (`packs/<name>/music/`).
5. **Synthesis.** `rustysynth` (pure Rust, MIT; a SoundFont 2 synthesizer, builds for WebAssembly) renders
   the notes at 48 kHz into the same stream as the APU, scheduled by the events' cycles. Each channel the
   instruments play is muted in the APU (a per-channel mask); the others and every effect stay the chip's.
   The SoundFont is the player's (a file in the user directory or a pack) unless one with a licence that
   allows shipping is found (**(open)**: GeneralUser GS's terms, FluidR3's size).
6. **Falling back.** Per channel and per song: what the decoder cannot place (no trigger seen, a pitch out of
   range, a wave that changes while it plays: Wario's voice and other samples) stays the chip's; the menu
   switches between both at once, to compare.

**Steps**

- [ ] Research: the sound engine's state in WRAM (the song playing, each channel's note, instrument, volume and
      whether an effect holds it), by the same search as Wario's place (docs/RESEARCH.md, item 9: begun
      2026-12-05; the channels' blocks found in WRAM bank 3, the effect's flag not yet: **(open)**)
- [x] The APU's event tap and per-channel mute (`Apu::set_tap`, `set_mute`; unit tests: writes at their dot,
      the samples unchanged with the tap on, a muted channel's silence, notes muting their channel)
- [x] The generic decoder (`rc_hw::music`): events to notes, bends, chords, drums; besides the plan, a silent
      trigger only ends a note and a trigger with only a new envelope restarts its loudness (the game makes its
      own envelopes so: each note is a silent trigger, the frequency, a trigger, and echoes at lower volume).
      Unit tests from made-up register writes: a scale, a vibrato, an arpeggio (a chord, or bends), a slide past
      the bend's range, an envelope fading to silence, a length, the DAC and the power, the two halves of a
      frequency, what stays the chip's (the sweep at work, a held channel, a wave rewritten while it plays)
- [x] Headless output to check by ear and eye: `RC_MUSIC_MIDI=file.mid` (the notes as MIDI), `RC_WAV=file.wav`
      (the sound as heard; the original and the instruments from two runs, `RC_MUSIC=original|instruments`),
      `RC_MUSIC_LOG=1|raw`; never committed or shared (the game's music; the audit refuses `.wav`, `.mid`,
      `.sf2`)
- [x] `rustysynth` in `rc-platform` behind the setting (`music`, menu MUSIC), the SoundFont from the user
      directory or the pack (`music/*.sf2`), the window's and the page's audio paths (the page: "Add SoundFont",
      kept in its storage; `tools/test-web.mjs` with `RC_WEB_SOUNDFONT` adds one and chooses MUSIC in Firefox
      without errors, 2026-12-05). Cost measured headless: 0.14 s more for 25 s of the title's music (some 0.5 % of a
      core); **(open)**: a phone, the browser's one thread
- [ ] The game's knowledge plugged in: per-song maps, effects left to the chip (the hook is there:
      `Surroundings::music_held`, each frame the channels an effect holds; nothing fills it yet)
- [ ] The default map tuned by ear over the 25 levels (**(open)**, the maintainer's ears)
- [x] The map file documented (README, docs/DEVELOPMENT.md, the file itself)
- [x] Tests over a recorded session (`games/warioland3/tests/music.rs`, ignored, the player's dump): the
      samples the same with the tap on; no channel the instruments took over sounding on the chip without a note
      read (3 000 frames of the title and demo, 19 000 of `tools/first-level-input`: none)

**What works (2026-12-05).** The title's and the first level's music are read as notes on the two squares and
the wave channel (the noise is left to the chip: the game's effects share it, and the jump's sound uses the
first square's sweep, which keeps it the chip's); levels of the converted channels match the original's
(measured over the title, `LEVEL` in `platform/src/music.rs`). **(open)**: effects on the squares that do not use
the sweep (the jump's second part slides on the second square and is played by an instrument), until the sound
engine's flag is found; the SoundFont's choice and the map's programs by ear; chords sounded as one patch's keys
(an instrument meant for one voice may thin out); the browser's cost with a large SoundFont.

**Risks.** Effects and music share channels (without the engine's state an effect could play as a note);
vibrato, slides and the wave channel's own timbres may sound flat as General MIDI programs; samples on the
wave channel must be recognised and left alone; a SoundFont costs memory (tens of MB) and CPU on a phone;
how good it sounds is a matter of taste, so the original stays the default.

### M6e – More languages (postponed)

German, Spanish, Italian and French, as the maintainer wants them: postponed (2026-12-05). What is known:

- **No patches**: fan translations exist as patches of our dump (a French, an Italian, a Spanish one);
  the maintainer decided against applying them (and their text is their translators' work). The Italian
  one also changes code (nine operands in bank 0x2B naming moved text).
- **Drawn over the game's text** (built, then taken out again while the source of the translations is
  open: commits 24477db, 89f1cad and 37be5ea, reverted): the game has no message engine (its text blocks
  are compressed screen layouts unpacked by the decoder at 00:0909, each named once by the scene code), so
  the messages are read from the cartridge at the start (in memory only, ids by their place:
  `bank:address#page`, the levels by code), found on the screen by the outline font's shapes (also a page
  still typing), and the translation drawn over the box with the TrueType font, reflowed, typed out with
  the game; the map's name pictures by the level's code. The game runs in English under it.
- **(open)**: from where the translations come. Never in the repository: neither the game's English or
  Japanese text nor a translation of it (the maintainer). Looked at: shipped encrypted with a key from the
  player's cartridge; machine translation while converting (pure Rust, candle: OPUS-MT's tiny models,
  51 MB a language, the whole text in about 3 s also as WebAssembly, a usable draft but no more; a small
  LLM in the browser being tried); files the player adds. Words drawn as pictures (title, pause, clear
  screens) and the credits are further open points.

### M7 – Converter and native platforms

- [x] `rc-emit-native`: Cranelift for `x86_64-sysv`, `x86_64-windows`, `arm64-linux`, `arm64-apple`,
      `arm64-windows`; position-independent blobs; control flow, cycles and the deadline check native, the
      common instructions inline, the rest through the runtime's `exec` (the same operations as lifted
      Rust); every instruction form difftested natively; the game's code in about 3 s per target
- [x] `rc-runtime::native`: blobs mapped executable (`memmap2`, the instruction cache flushed on Windows
      ARM64), or run in place from the program's `__TEXT,__rcode` (iOS); the dispatcher runs native and
      Rust entries alike
- [x] Discovery without traces: `games/warioland3/seeds.txt` (`recomp seeds`, addresses only) makes the
      converter's map the same as the traced one (63 265 instructions, all executed code; 71 384 since the
      attract demo's seeds)
- [x] `rc-convert`: templates and packages as zip, AppImage (TechnoMageRecomp's SquashFS writer), signed
      APK and IPA (its APK and Mach-O writers); `recomp template`, `recomp convert`, `recomp native`
- [x] Windows packages as one `.exe`: the code, the dump and `LICENSES.txt` appended to the program
      (`rc_convert::bundle`, read by `rc_runtime::bundle`; `--licenses` prints them); tried here with a
      Linux shell so filled (the Windows program itself untested)
- [x] The Windows program as a windowed one (no console window; started from a console, it writes to
      it) with its icon and version information: `tools/icons/warioland3.svg` rendered by the build
      script (`resvg`, feature `exe-info`, part of `sdl-static`) into a `.res` the linker takes (MSVC
      targets); the version information is byte for byte what `llvm-rc` makes (linking untested here)
- [x] End to end here: a shell built without lifted code (`RC_NO_GENERATED`, SDL3 static) as the Linux
      template, the converter's package (zip and AppImage) from the dump in 3 s, run unpacked: the same
      frames as the interpreter over the recorded session
- [x] The release workflow (`.github/workflows/release.yml`): shell templates for every system on
      GitHub's runners (Windows x86-64 and ARM64, Linux x86-64 and ARM64 on the oldest Ubuntu, macOS
      universal, iOS, Android) and a converter per desktop system with all of them; `recomp` carries the
      manifest and the seeds, so it needs no repository. **Not run yet** (nothing pushed)
- [x] Android: `tools/build-android` builds SDL3 (`libSDL3.so`) from the sdl3-src crate's source with the
      NDK, the shell as `libmain.so` (`SDL_main`), and SDL's `SDLActivity` from SDL's own Java into
      `classes.dex` (no Java here); the shell reads the dump and its code from the APK's assets through
      SDL. Built here (SDK 35, NDK 27) and converted: the APK with the dump and both code blobs, signed
      (v2), 25.6 MB in 9 s. **Untested on a device**; always fullscreen (SDL's sticky immersive mode), the back
      button the settings menu (trapped, so it no longer ends the app)
- [x] Licences in every package: `recomp template` (run in the repository) adds `LICENSES.txt` beside the
      program (the app bundle, the APK's assets): the project's MIT, OmniScale's Expat notice, the font's OFL, and the
      licence of every crate and library linked in, from `cargo metadata` (SDL3 through sdl3-src), each
      text once; the page links its own (`tools/build-web`)
- [x] Android's launcher icon: an adaptive icon in android/res (the SVG's shapes as vector drawables, the
      drawing inside the safe circle), compiled by aapt2 in tools/build-android. **Untested on a
      device** (and no SDK here now: built by the templates workflow)
- [ ] The release workflow run and fixed until green
- [ ] Each package started on its system by hand (Windows, ARM64, Android: none here)
- [x] macOS and iOS switched off (2026-12-03) and on again (2026-12-05): `platforms.json`, their template
      jobs, CI's macOS run and the release's macOS converter. **(open)**: both tried on a device; the
      macOS app notarized
- [x] Nintendo Switch (homebrew `.nro`, decision log 2026-12-05): Rust's std for a target of our own
      (`switch/`, aarch64 Horizon on devkitA64's newlib and libnx, a pinned nightly, std's libc patched,
      `getrandom` and `sysconf` in `rc_platform::horizon`); SDL3 release-3.4.18 with the sdl3-switch
      backend; `tools/build-switch` in devkitPro's pinned image; the game's code in a 16 MiB section of the
      program's text segment, filled by the converter (`rc_convert::nro`, no JIT), the dump and the
      licences in the `.nro`'s RomFS, the icon (the SVG, `nro-info`) and the NACP in its assets
- [x] `recomp convert --system switch` and the page ("Nintendo Switch") make the `.nro` from the dump in
      about 3 s (32 MB; the template 8 MB, deflated); the templates workflow's job `switch` builds the shell
      in the container, so Pages and the release carry it. **Not run on GitHub yet**
- [x] Tried in an emulator (Ryubing 1.4.0, headless, in Docker with Xvfb and lavapipe; no keys, no firmware):
      the `.nro` starts, mounts its RomFS, finds the dump and runs the native code from its own section;
      the intro, the title (16:9, smoothed tiles, the round font), the attract demo, then by keys the
      settings menu (− and +, moved and closed), NEW GAME, the story, the temple's talk, the map and the
      first level, Wario walking and jumping; the music heard in a capture of the emulator's sound; the
      save written. It found two bugs: the backend reports the Switch's A as SDL's south button (A and B
      swapped; now by the pad's labels on the Switch), and the SD card refuses to rename onto a file (the
      save is replaced so now)
- [ ] The Switch package on a real console (**(open)**: none here); the speed there with `tiles = smooth`
      (the emulator runs at 31 to 39 frames a second and says nothing about it); rumble (the backend has
      none) and the touch screen (none either); the menu's window lines (size, full screen, vsync, touch
      pad) and PAD A/B (A and B are the pad's own there) mean nothing on the Switch and could go

### M8 – Browser

- [x] `rc-emit-wasm`: the code module (wasm-encoder): the player's memory, table and helpers imported, a
      function's blocks as `br_table` cases in a loop, the entries in the `rc.entries` section
- [x] `warioland3-web`: the runtime and the hardware for `wasm32-unknown-unknown` behind plain exports; one
      frame per call, the machine stopping at its end and lifted code unwinding to the dispatcher, so no
      JSPI (decision log)
- [x] `rc-web`: the converter for the page (identify, the code module, packages with Cranelift built for
      wasm32), plain exports; its output byte for byte the CLI's (code module and Linux package)
- [x] `tools/play-node.mjs`: both modules in Node; the code module gives the same frames as the native
      program over the recorded session (18 400 frames, about 4 300 frames a second)
- [x] The page (`web/`): the dump picked and checked, a package per system from the site's templates, or the
      game stored in OPFS and played (`play.html`: canvas, keyboard, gamepads, touch, an AudioWorklet,
      saves in OPFS); `tools/build-web` makes the site, the Pages workflow publishes it with the templates
      of every system offered, built from the same commit (`templates.yml`, shared with the release)
- [x] The page in a real browser: `tools/test-web.mjs` drives Firefox (headless, geckodriver) through it:
      a wrong file refused, the dump recognised, converted for the browser in 0.6 s, played from OPFS with
      keys and fast forward, saved, reloaded with the save, no errors, 60 animation frames a second; a
      Linux package made on the page is byte for byte the CLI's. It found two bugs (saves never stored, a
      zip named .AppImage)
- [x] The player's settings (its bar's Settings button, or F1): colours (`wl3_set_colors`), frame blending,
      whole pixels, volume, the on-screen pad, fast forward; kept in the browser's storage, the game waits
      while they are open; `tools/test-web.mjs` opens them, switches the colours and reloads
- [x] The browser as the window (the maintainer's request): the window's settings file and menu (all but its
      size and vsync; changes at once), the wider view with its objects, smoothing between frames on fast
      displays, tiles as textures plain, smoothed or from a pack (packs kept in OPFS by "Add pack"), drawn
      with WebGL 2 from the atlas the window uses too (`rc_platform::atlas`, taken out of the SDL shell;
      packs from memory, `tiles::Pack`). `tools/test-web.mjs` works the menu with keys: LCD colours, the
      frames a second, 16:9, smoothed tiles (471 quads), save and reload, a pack chosen. **The smoothing
      untested on a fast display**, a pack's pictures in the browser not yet seen
- [ ] By hand: Chrome and Safari, sound, gamepads, touch on a phone
- [x] The code module does the common instructions itself, as the native back end does (memory through
      the page tables, the ALU, inc and dec, moves, bit, res, set, ei, di): 6 500 frames a second in Node
      (4 300 before; the interpreter in the player 5 950); the same frames over the recorded session
- [x] A difftest of every instruction form for the code module, as the native one has:
      `tools/difftest-wasm.mjs` runs runtime/difftest built for wasm32 in Node (498 forms × 40 states;
      a wrong flag on purpose fails it), in CI

### M9 – Release v1.0

- [x] Version 1.0.0 (`VERSION`, the workspace's crates), release notes with the known issues
      ([CHANGELOG.md](../CHANGELOG.md)), the README rewritten for players
- [ ] Played through on every system (M4's playthrough by hand; the Windows and Android packages on devices)
- [ ] Tag `v1.0.0` (the release workflow builds the converters with every template)

## Performance

The Game Boy Color is slow (8.4 MHz at double speed) and any modern machine runs it fast; the aim is to spend
as little as possible anyway, so phones stay cool, the browser is smooth and fast forward is fast. The
measures, roughly by their weight. **Status:** 1, 4, 8 and 9 are in place; 2, 3, 5 and 6 are not, since the
exact model (a deadline check per instruction) already costs only about 0.075 ms of a frame's 16.7 here
(docs/RESEARCH.md, "Measurements"); they wait until a slower target needs them (M5).

1. **Native code, no decoding.** Every ROM function lifted ahead of time; `rustc` for development builds
   (optimised, fat LTO in `dist`), Cranelift for the converter, WebAssembly in the browser.
2. **Cycles per block, one compare per block.** The lifter sums the cycle counts of a block's instructions at
   lift time; lifted code adds that sum once and compares `cycles` with `deadline` only at block ends (and
   before I/O, see 4). The runtime is entered only when the next hardware event is due.
3. **Idle time skipped.** `halt` jumps straight to the next event. Busy-wait loops that poll LY, STAT or a
   variable set by an interrupt are recognised (a pattern match on the lifted block, or a manifest hint) and
   skip to the next event that can change what they poll. The game spends most of each frame waiting.
4. **Lazy hardware.** The PPU, the APU and the timer are not stepped; they catch up when the CPU touches their
   registers or when their deadline passes: the PPU renders whole lines, the APU fills its buffer once a frame.
   Lifted code flushes its cycle count right before an I/O access, so the catch-up is exact to the cycle.
5. **Memory accesses resolved at lift time.** Most addresses in SM83 code are constants (`ld a,(nn)`, `ldh`):
   bank 0 reads become constant loads from the ROM, HRAM and I/O accesses go straight to their array or
   register handler, WRAM bank 0 to its array. Dynamic addresses go through one table lookup by the top four
   bits (`read_page`/`write_page`); only null pages (OAM, I/O, MBC writes) take a call.
6. **Flags only where they are read.** Flag liveness per block (as TechnoMageRecomp's `flags.rs`): most
   arithmetic never computes H or N.
7. **Calls as calls.** Guest calls are host calls, `ret` a host return with one compare (the model in
   ARCHITECTURE.md); the dispatcher is needed only for indirect jumps, mismatched returns and interrupts, with
   one hash table of every block start.
8. **The picture once a frame.** The PPU writes final `0x00RRGGBB` pixels through a palette cache (palettes
   change rarely); the platform uploads 92 KiB to one streaming texture; SDL's renderer scales on the GPU.
9. **No threads to hand over between.** The guest runs on the main thread and is paced inside its VBlank:
   no locks, no copies of the frame between threads.
10. **The wider view by lines and cells** (2026-12-04): what a line shares (its scroll, its world row,
    whether the window covers it) once a line, the screen's part copied as a block, the pixels of one cell
    as a run, each cell looked up once for its 8 lines (the map and the tile layer's number), the buffers
    kept between frames; the tile layer's lookups with a fast hash (Fx's) instead of SipHash. Headless, the
    first level (`tools/first-level-input`, 19 000 frames), a frame's time for the view (the host's part):

    | View | before | after | with the tile layer: before | after |
    |---|---|---|---|---|
    | 256 × 144 (16:9) | 274 µs | 73 µs | 331 µs | 103 µs |
    | 448 × 192 (21:9, zoom 75 %) | 812 µs | 210 µs | 955 µs | 279 µs |

    The PPU's own tile layer (any view, tiles as textures) fell from 250 to 160 µs a frame (103 without
    it). Every frame's view, its pixels and its tile layer, is the same as before to the bit
    (`RC_VIEWHASH`, the title and demo and the first level at three view sizes).
11. **The tiles' atlas** (2026-12-04): its maps with the fast hash, a run of a quad continued by one
    compare of the raw pixel source, a patch's rows inside the picture copied whole. The first level
    (`tiles_cost` in `tests/wide.rs`), the time a frame for the tiles, median: 16:9 at factor 8 from
    0.67 to 0.43 ms, 21:9 at zoom 75 % and factor 4 from 1.21 to 0.78 ms. The atlas's output, every
    upload, quad and corner, is the same to the bit (`RC_BENCH_EXACT=1`: every texture smoothed in its
    frame, so the output does not depend on the time; its hash compared). The bench prints a second
    hash, the picture's: each quad's place and its texture's pixels, wherever the texture lies in the
    atlas (for changes that only move textures to other slots).

## Tiles as textures

The plain picture is 160×144 pixels and stays the reference. With the tile layer on, the PPU also records,
for every pixel, where it came from: the background or window tile (its address in VRAM, its bank, the row and
column in it after flipping, its palette) and, if an object shows there, the object's tile likewise. Raster
effects need no special case: a scroll change in the middle of a line simply makes the pixels after it come from
other tile columns.

The platform turns that into textures. Each tile in use is identified by its contents (its 16 bytes and its
four colours), so a tile copied elsewhere in VRAM or reloaded later is the same texture; its pixels with the palette's
colours go into an atlas texture. The frame is drawn as quads: a run of pixels on a line from one tile row is
one quad sampling that row, and equal runs on the following lines of the same tile merge into one quad, so a
screen without raster effects is about 20×18 background quads plus the objects. Because a quad samples the
tile's texture rather than copying its 8 pixels, the texture behind it can be anything of the same aspect:

- **edited tiles** from a texture pack (a PNG per tile hash, larger than 8×8 if wanted, with alpha),
- **enlarged tiles** from OmniScale at the size they are shown at, computed once per tile and its surroundings (so smoothed
  edges run on across tile borders),
- **text** drawn from an outline font: a pack's `glyphs.txt` maps tile shapes to characters, and those quads
  take their glyph from the pack's TrueType font.

Objects are drawn over the background in the same pass, with alpha, so smoothed or edited edges blend with
whatever is behind them. The cost stays small: one pass over the frame's pixels to build the quads, and only
new tiles are uploaded.

## Definition of done (per release)

- The game can be played to the end natively and in the browser.
- Lifted and interpreted runs give identical frames for the scripted runs in `tools/`.
- No interpreter fallback in ROM code during a playthrough.
- The converter produces every package from the player's dump.
- Docs current: PLAN ticked, RESEARCH answered, TARGETS and the manifest in sync.

## Risks

| Risk | Impact | Plan |
|------|--------|------|
| Bank switching hides call targets | functions not found; the interpreter runs them (slow, but correct) | bank tracking, manifest hints for the game's far-call routines, run traces of a playthrough, misses logged |
| Stack tricks (return address popped, inline data, computed returns) | host stack and guest stack disagree | the return check after every call and enterable block starts (ARCHITECTURE.md): correctness never depends on the host stack |
| Mid-scanline effects (palette or scroll writes during mode 3) | wrong pictures in raster effects | the PPU replays mid-line writes at their dot; `cgb-acid2` and frame comparisons against the interpreter; hand-checked against hardware captures where needed |
| Interrupt latency, should checks move to block ends (M5) | an interrupt a few instructions late | today the deadline is checked before every instruction, so interrupts come at the interpreter's instruction; batching only with the frame comparisons unchanged |
| SDL3 brings C (and Java on Android) | the "Rust only" rule | our sources stay Rust; SDL3 is a dependency built by its crate, and its Java classes are compiled by CI from SDL's source (decision log) |
| `rustc` on lifted code | build times | shards per bank group, as TechnoMageRecomp (measured in M3); Cranelift for quick turns |
| Browsers | Safari, phones | no JSPI needed (one frame per call); tested in Firefox only so far (`tools/test-web.mjs`) |
| Copyright | the project's existence | no ROM, no code, no disassembly, no artwork in the repository or its downloads; the player converts their own dump on their own machine |

## Open questions

Tracked with answers in [RESEARCH.md](RESEARCH.md):

1. How does the game switch banks and call across banks (its far-call routine, its bank shadow variable)?
2. Which jump tables and inline-data calls does it use?
3. What does it run from RAM besides the OAM DMA routine?
4. Does it use mid-scanline raster effects, HBlank HDMA, double speed, the infrared port, the RTC-less day and
   night cycle?
5. Which other dumps exist (Nintendo Switch Online, 3DS Virtual Console) and do they differ?
6. Save states: lifted code keeps guest state on the host stack between calls, so a state can be saved only
   where the host stack is empty (the dispatcher's loop); is there such a point once a frame?
7. Wider views (M6c): where is the level's tile map, how far has the game filled the BG map around the
   screen, and how does it decide which objects live and are drawn? (The first two answered for the first
   level.)
8. The sound engine (M6d): where does it keep the song, each channel's note, instrument and volume, and
   whether an effect holds a channel?

## Decision log

| Date | Decision |
|------|----------|
| 2026-12-02 | The project follows TechnoMageRecomp: MIT license, the workspace and crate layout, the manifest, the converter with CLI and browser page, the shell templates, CI and packaging, the conventions (`CLAUDE.md`, `CONTRIBUTING.md`). Platforms as `platforms.json` there: Windows, Windows ARM64, Linux, Linux ARM64, macOS, Android, iOS, the browser. |
| 2026-12-05 | **Music by instruments: notes read as the APU is written, the mute per note** (M6d): the decoder runs inside the APU on each register write while `music = instruments` (nothing when off), so a channel is muted on the chip from the very write that starts a note the instruments play, and unmuted from the one that starts a note they cannot (the sweep at work, a key out of range, a wave rewritten while it plays, a channel an effect holds); notes reach the host each frame placed on their samples by their dots. `rustysynth` (pure Rust, MIT; its crate carries no licence file, so its text is in `LICENSES/` for `recomp licenses`) plays them; the SoundFont is the player's (`music/*.sf2`), none ships. The noise channel stays the chip's by default (the game's effects share it). |
| 2026-12-05 | **A Windows package is one `.exe`** (the maintainer's call, instead of a zip with `data/`): the converter appends the files to the template's program (directory and trailer at the end, `rc_convert::bundle`), and the program reads them from its own file before looking beside it. Windows ignores bytes after the last section, so nothing in the PE is rewritten and the converter page can do it as well; a signature on the shell would not survive (the shells are not signed). A real resource section was not needed: the code is copied into executable memory anyway. |
| 2026-12-05 | **The Windows program's icon from the SVG at build time**, not a copy of it in the repository (the maintainer's call): `games/warioland3/build/windows.rs` renders `tools/icons/warioland3.svg` with `resvg` (pure Rust, a build dependency only for `exe-info`) and writes the icon and version resources as a `.res` itself, so no resource compiler and no C tool is needed. Windowed subsystem, attaching to the parent's console when there is one. |
| 2026-12-05 | **Rumble from the game's sound effects** (the maintainer's call: on by default, gamepads and phones): the game has no rumble of its own, but each thing that hits hard has its sound, asked for by number through one stub. Lifted and native code call it directly, so it is watched where every back end goes through the runtime: the MBC write that maps the sound engine's bank, told apart by the return addresses on the stack (`CallWatch`, general; the numbers and strengths in the game module). Reading the engine's RAM instead was tried: the request is gone by the frame's end, and a repeated effect looks the same as a held one. |
| 2026-12-05 | **Rewind by running frames again from kept states** (the maintainer: a setting, off by default, and a touch button in the top left corner held to go back): a state at each frame's end, as VBlank begins and after the buttons for the next frame are set, is everything the next frame depends on; going back puts one back and runs a frame from it, so the frame shown is made as the game made it (the wider view, the tiles, the objects) instead of keeping pictures. Lifted code holds the host stack, so a state is only put back once the run stopped and lifted code unwound (as at a teleport), then the rest of the service it was taken in runs. The memory kept as the XOR of neighbouring frames, runs of equal bytes left out: about 1.9 KiB a frame instead of 80 KiB. |
| 2026-12-05 | **The Nintendo Switch as a homebrew `.nro`, with SDL3** (the maintainer's call): SDL3 release-3.4.18 (commit 829a65d7) with the Switch backend of github.com/neomody77/sdl3-switch (commit 182e5112, `sdl3-switch.patch` by SHA-256, `git apply -p3`), built statically with devkitPro's `Switch.cmake` in the devkita64 image pinned by digest; its video is EGL and GLES 2 over Mesa (switch-mesa), so SDL's GLES 2 renderer draws as everywhere. **devkitPro's libnx and newlib (and Mesa, libdrm_nouveau, the GCC runtime) are the Switch's system libraries**, as the C library and the system's libraries are on the other systems: "Rust only" stays the rule for our sources, SDL3 the one C dependency we build; `LICENSES/Switch.txt` names them in the template's `LICENSES.txt`. |
| 2026-12-05 | **std on the Switch from a target of our own, not `no_std`**: Rust has no std target for the Switch (the tier-3 `aarch64-nintendo-switch-freestanding` is `no_std`, which the runtime, the platform and every crate would have to give up). `switch/aarch64-nintendo-switch-newlib.json` is aarch64 with `os = horizon`, `env = newlib`, the `unix` family (as the 3DS's std target), PIC, no ELF TLS (std's thread locals by pthread keys) and panics that abort; std is built for it from source by a pinned nightly (`switch/rust-toolchain.toml`, only there) with `-Zbuild-std`. std's newlib code fits devkitA64's newlib, which libnx backs with the system's threads, the SD card and clocks; the libc crate knows only the 32-bit 3DS, so `tools/build-switch` patches a copy of std's source (its libc: `dev_t`/`ino_t` shorts, `off_t`/`blksize_t`/`blkcnt_t` longs, an 8-byte `pthread_condattr_t`, `O_CLOEXEC` 0x40000; each checked against the headers with sizeof and offsetof) and points cargo at it; the two functions std calls that newlib lacks, `getrandom` (libnx's `randomGet`) and `sysconf` (pages, three cores), are Rust in `rc_platform::horizon`. A `[patch]` in our workspace does not reach std's build, hence the copy. |
| 2026-12-05 | **The Switch runs the game's code from the program's own text segment, no JIT**: homebrew gets no memory it may map executable without JIT rights (and those differ between loaders and emulators), so, as on iOS, the shell reserves a section for the code: 16 MiB in `.text.rcode`, page aligned, marked `RCSPACE` with its size so the converter finds it in the `.nro` (which has no section table), zeros else. The converter writes iOS's directory and blobs there (`rc_convert::section`) and the homebrew loader maps it executable with the rest of the text; an NRO carries no hashes of its segments, so nothing else changes. The dump and the licences go into the RomFS of the `.nro`'s asset section (libnx mounts it as `romfs:`; written by `rc_convert::nro`, looked up by libnx's hash), the icon and the NACP that `tools/build-switch` put there stay. The Linux ARM64 blob runs unchanged: the same calling convention, Cranelift leaves x18 alone, and the code calls nothing of the system's. The template keeps the shell deflated (8 MB instead of 30), so the page downloads little. |
| 2026-12-05 | **The Switch tested in Ryubing, in Docker** (the maintainer: in an emulator, never on the desktop, no Nintendo files): Ryubing 1.4.0 (a maintained Ryujinx) loads homebrew without keys or firmware once the `.nro` has an asset section (one without is refused), headless (`--no-gui`) under Xvfb with Mesa's lavapipe for Vulkan; only the software page table works in a container (the host-mapped modes abort). It runs the game at 31 to 39 frames a second there, enough to see it start, draw, sound and take the pad (keys by xdotool, screenshots by xwd, the sound through SDL's disk driver); speed and smoothing on the real console stay to be measured. |
| 2026-12-02 | **SDL3 is the platform** (the maintainer's call), unlike TechnoMageRecomp's Bevy: a 160×144 picture needs no 3D API, and SDL3 brings window, renderer (Vulkan, Direct3D 12, Metal, OpenGL), gamepads with their mapping database, touch, audio streams and the mobile systems in one tested library. Called through `sdl3-sys` (the C API) behind `rc-platform`; nothing above it names SDL. Development links the system's SDL3; CI and the templates build it from source and link it statically (`sdl-static`), so packages carry nothing beside the program. |
| 2026-12-02 | **"Rust only" means our sources**: no C, C++, assembly or Java in the repository, and no C compiled for our code. SDL3 is the one C dependency, built by its crate; on Android its `SDLActivity` Java classes are compiled by CI from SDL's source into the template (SDL has no NativeActivity backend). |
| 2026-12-02 | **No SDL in the browser**: SDL3 on the web needs Emscripten, and the converter page makes the game's code as a WebAssembly module of its own at run time. As TechnoMageRecomp: the runtime builds for `wasm32-unknown-unknown` with plain exports for `web/player.js`. |
| 2026-12-03 | **The browser as the window**: the settings, the menu, the view and the tiles live in Rust shared with the window (`rc_platform::{settings, menu, atlas, tiles}`, the game's `wide.rs`); the runtime module lays out each picture and the page only draws rectangles and quads with WebGL 2, so the two cannot drift apart. The page keeps the settings file's text and the packs; the window's size and vsync stay the window's. |
| 2026-12-02 | **No download**: Wario Land 3 is Nintendo's and sold today, not abandonware. The converter (CLI and page) takes the player's own dump, checked by SHA-256 against the manifest; nothing in the project fetches or ships it. |
| 2026-12-02 | **The interpreter first** (M1): an exact SM83 interpreter with the whole Color Game Boy runs the game before anything is lifted. It is the reference for difftests and frame comparisons, gives the run traces discovery needs, and stays as the fallback for code in RAM and for anything discovery missed. |
| 2026-12-02 | **Calls as host calls with a return check, every block enterable**: lifted `call` is a host call; `ret` pops into `pc` and returns; the caller continues only when `pc` is its continuation, else it returns too and the dispatcher enters the code at `pc`. Since every block start is an entry, the guest stack alone decides where execution goes (stack tricks work), and a long chain of jumps between functions can always be cut by returning to the dispatcher. |
| 2026-12-02 | **The guest on the main thread, paced in its VBlank**: the runtime calls `Host::frame` when the PPU enters VBlank; the platform shows the picture, reads input and waits there. No guest thread, no hand-over (TechnoMageRecomp needed one for Bevy's loop). |
| 2026-12-02 | **Tiles as textures** (the maintainer's call: edit tiles, upscale them, draw text from an outline font): the PPU records each pixel's source tile as an option, and the platform draws the frame from SDL textures of the tiles in use (section "Tiles as textures"). Done with SDL's renderer (`SDL_RenderGeometry` on an atlas), no shaders. The scaler is our own (MIT, TechnoMageRecomp's), not xBRZ: xBRZ is GPL-3, the project MIT. Fonts are rasterised in Rust, not with SDL3_ttf, which would be a second C library. |
| 2026-12-02 | **Tile identity by contents and colours, packs by shape**: a tile is the same texture wherever it sits in VRAM and whenever it was loaded; packs name a picture by the tile's shape (any colours) or by shape and colours, since the game fades by changing palettes (one shape is seen in many colours: 3 400 variants in the first thousand frames). |
| 2026-12-02 | **Discovery trusts the traces first, then bank summaries, never a guess about the bank**: what a trace executed is code for certain and placed before any walk; the bank in bank-0 code is a set of possible banks, carried from callers and changed by what each called routine is known to leave mapped (a summary per routine); where it is not known, the site stays dynamic (the lifted code will dispatch on the mapped bank there) rather than being guessed. A wrong static target would run the wrong bank's code; a dynamic one only costs a lookup. |
| 2026-12-02 | **Lifted code first exact, then fast**: generated code counts cycles as the interpreter does (each memory access on its cycle) and compares the deadline before every instruction; the runtime lowers the deadline whenever an interrupt is due or `ei` takes effect. So the lifted program takes every interrupt at the same instruction as the interpreter and gives the same frames, which is the main test. Batching cycles per block and checking once per block are M5's, each measured against the frame hashes. |
| 2026-12-02 | **No IR yet**: `rc-emit-rust` writes the decoded instruction (`rc-sm83`) as calls to `rc_abi::ops`, which `rustc` inlines; the same operations as the interpreter's, held to them by the difftests. `rc-ir` comes with the second back end (Cranelift, M7) or the block-level optimisations (flag liveness, M5), whichever is first. |
| 2026-12-02 | **Leaving through the dispatcher**: a lifted function makes a host call only for a guest `call` to lifted code, and checks the guest returned to the continuation; jumps into other functions, `jp hl`, banked targets of bank-0 code and every surprise set `pc` and return, up to the dispatcher, which enters the code at `pc` (every block start is in the table) or interprets. The host stack never holds a frame the guest abandoned. An interrupt is entered by setting `pc` to its vector; its handler runs through the dispatcher like any other code. |
| 2026-12-02 | **Cycles in machine cycles in lifted code, dots in the hardware**: lifted code adds constant machine cycles; the runtime converts with the speed in effect (4 dots, 2 in double speed). Speed changes only at `stop`, which always enters the runtime. |
| 2026-12-03 | **No JSPI**, unlike TechnoMageRecomp: the page runs one frame per call. The machine stops at the frame's end and lifted code unwinds to the dispatcher, which it may do at any instruction anyway; the next call carries on at `pc`, the guest's own stack holding what is still to return to. So the player needs nothing a browser may lack, runs in Node for tests, and keeps one thread. |
| 2026-12-03 | **No IR after all**: Cranelift (M7) and WebAssembly (M8) emit straight from `rc-sm83`'s decoded instructions, each with the common instructions inline and the rest through the runtime's `exec`, held to the interpreter by the same difftests. An IR would pay off only for block-level optimisations (flag liveness, cycle batching), which wait for a slower target (M5); `rc-ir` stays an empty crate until then. |
| 2026-12-04 | **Smoothing on a time budget** (the maintainer: a fast phone ran at 40–60 frames a second with smoothed tiles): a frame smooths the textures it lacks only as far as 2 ms allow (measured; a fixed 12 in the browser, which has no clock and one thread), the others wait for the frames after while the plain picture under the tiles shows there. A new screen or a fade comes in over a few frames instead of holding one up for tens of milliseconds; the textures are the same once made. |
| 2026-12-03 | **Wider views as an option of the PPU, not of the game**: widescreen, zoom-out and interpolation (as sml2-rs) are drawn by the runtime around the unchanged 160 × 144 picture, from a map the game module gives (for Wario Land 3 the level's block map in cartridge RAM); the game's own state is changed only by an opt-in (objects active in a wider window), off by default. Interpolation draws between two finished frames one frame behind and never feeds back. |
| 2026-12-03 | **Saves are edited with a tool of our own** (`wl3save`, the maintainer's request): the format is described in our words (docs/SAVES.md), the chests' table is read from the player's dump at run time, nothing of the game is kept. The tool writes every copy and all three sums of each, as the game does, since the game clears a record whose sum is wrong. |
| 2026-12-03 | **The wider object window waits**: the game keeps objects within 24 pixels of the screen; a wider window alone would show nothing in the wider view (OAM's 8-bit x cannot place an object far left of the screen, and objects wholly off screen are left out because games park unused ones there). It needs objects drawn from the game's own object table, a project of its own. |
| 2026-12-03 | **Objects made for the wider view** (the maintainer's request): with a wider view the game module makes the level's objects as far beyond the screen as the view reaches, as the game's own routine does (same slot bytes), between frames while the game waits in HALT; only blocks that come into reach (so a defeated enemy returns as in the original, once its place was out of reach), inside the room and the game's keeping window, two slots left free. A change to the game, so a setting (`wide_objects`), on with a wider view since a wider view is chosen for it; off gives the original's timing. |
| 2026-12-03 | **Objects beyond the screen from the game's object table**: the view draws every object the game keeps from its slot (place, frame, frame table in the ROM), not from OAM, whose 8 bits cannot place them; a view change only, held to OAM in every level. Making objects earlier, for the part ahead, would change the game and waits (they are made with the BG ring's columns). |
| 2026-12-05 | **Pixels by default on the Switch** (the maintainer): `tiles = plain` there (no smoothing, nearest scaling), `smooth` everywhere else; a default per target (`DEFAULT_TILES`), the setting as ever. |
| 2026-12-05 | **macOS and iOS switched on again** (the maintainer): `platforms.json` true, their template jobs (the universal macOS shell, the iOS shell with its code section), CI's macOS run and the release's macOS converter back. The macOS app is ad-hoc signed and not notarized (right-click → Open the first time); the IPA is unsigned, for a sideloading tool to sign. Neither tried on a device yet. |
| 2026-12-03 | **macOS and iOS switched off** (the maintainer's call): `platforms.json` says so, and the converter page, `rc-convert` and `recomp` read it; the release workflow and CI skip them. Nothing is removed: the Mach-O writer, the universal shell and iOS's code section stay, so switching them on is that file and the two workflows. |
| 2026-12-03 | **The page builds its own templates** (the maintainer could not test Android: no release, so no templates): the shells' jobs moved into a reusable `templates.yml`, called by the Pages workflow on every push to main and by the release. Slower Pages runs (each system's runner), but the page always offers what `platforms.json` offers, from the same commit; the Pages run fails when a template is missing. As TechnoMageRecomp's Pages workflow. |
| 2026-12-03 | **Saves as JSON** (the maintainer's request): the shell and the page write `WarioLand3.json`, made from the battery RAM at every save and back into it at start, and read the raw `.sav` only when there is no JSON. Names for every known byte, hexadecimal for the game's own state, `raw` and `other` for the rest, so nothing the game reads is lost; one copy of each record (the one the game would take) rather than all six, since the copies only guard against a write cut off, which the shell's write-and-rename already prevents. `extra` holds what the original has no room for and is kept as found. Version 2 (2026-12-03): every byte by name, the level too (Wario, the camera, each object slot, the map by rows of blocks); bytes whose meaning is open in named `open` places by address, not in `raw`; version 1 is not read (not needed, the maintainer). |
| 2026-12-03 | **The original by default, everything else a setting** (the maintainer's call): what changes the picture, the sound or the play is off unless chosen; conveniences that leave the game as it is (fast forward, the settings menu) are on but can be switched off. Exact speed-ups (lifted code, a waiting loop run at once) are not settings: the frames are the original's. |
| 2026-12-04 | **Improved by default** (the maintainer's call, replacing "the original by default"): the settings start with `tiles = smooth`, `font = on`, `interpolate = on` (SMOOTH SCROLL), `view = window` and `sprite_limit = off`; `frame_blend` stays off. Every change is still a setting, and headless runs keep the original's frames (no tile layer, the sprite limit, no view unless asked). |
| 2026-12-04 | **Smoothing at 60 Hz by drawing half a frame late** (the maintainer: smooth scrolling and sprite motion on 60 Hz phones and browsers): a display no faster than the game shows one picture a frame, so smoothing can only come from where in the frame it is taken; half way from the frame before evens the game's uneven steps (1 and 2 pixels in turn, a pixel every other frame) for 8 ms of latency, and needs objects placed in fractions of a pixel (four times finer: half pixels at 60 Hz, quarters at 120 Hz). A filter over more frames could even out more (steps of 1, 1, 2) but lags further and overshoots where motion stops; not done. |
| 2026-12-03 | **A font that comes with the program** (the maintainer's call: the font shipped, the setting only on or off): M PLUS Rounded 1c Bold, under the SIL Open Font License (shipping, subsetting and embedding allowed, no reserved name), rounded like the game's look and with Latin and kana in one font; the bold weight is closest to the game's heavy pixel letters. Cut down to the characters of the glyph table, so it adds 45 KB (73 KB with the Japanese names' kanji) to the program and the browser module instead of 3.5 MB. A pack's `font.ttf` still takes its place. |
| 2026-12-03 | **OmniScale for smoothing** (the maintainer's call: the 4× scaler looked pixelated on 4K): SameBoy's OmniScale, ported to Rust (Expat licence, its notice in the source and the README; xBRZ stays out, GPL-3). It draws any factor, so textures are made at the size the picture is shown at and the GPU enlarges nothing; the cost (about 0.85 ms a frame at 4K, more on a new screen) is the CPU's, on threads. Our own changes: the decisions once per quarter of a texel, transparency as a difference and premultiplied blends for objects, the picture's edge repeated. |
| 2026-12-03 | **Wide enemies with the wider view, not a setting** (the maintainer's call): making objects as far beyond the screen as the view reaches comes with `view`/`zoom`; the `wide_objects` setting and its menu line are gone (an old file's line is read and ignored). The change to the game stays apart in the code only, by a constant (`rc_platform::WIDE_OBJECTS`) that nothing in the game can change. |
| 2026-12-04 | **The sprite limit a setting, on by default** (the maintainer: Wario and enemies see-through for a moment): the PPU drops objects past ten a line as the hardware does; `sprite_limit = false` draws them all but times mode 3 for ten, so the frames the game sees, and the frame hashes, stay the original's. |
| 2026-12-04 | **The wider view stops at a room's sides** (the maintainer: no bars left and right in a level, Wario in the middle as long as possible, rooms narrower than the view as they were, the original untouched): where the room's left and right edges (the camera's bounds plus the screen) lie farther apart than the shown view is wide, the view is kept inside them and the screen moves off its middle (`screen_place`; the game module gives the sides). The picture itself, the game's frames and the view without a room are unchanged; smoothing moves the view by its own step and the objects by the camera's, which are the same wherever the view is in the middle. In the 25 level runs the frames with a bar at the view's left edge fell from 63 070 to 13 186, at the right from 34 044 to 12 709 (narrow rooms, fades). |
| 2026-12-04 | **Android: asked for 120 Hz again and again, not a game** (the maintainer: still 60 Hz on a 120 Hz phone): the request is repeated every ten seconds (one made before the window shows may be lost), the manifest no longer says `appCategory="game"` (systems cap games' frame rate: a default of 60 for games, a maker's game service), and with `show_fps` a second line showed the display's measured rate and what the system answered (dropped again the same day: the maintainer wants one line, the game's frames a second and the display's Hz; the answer goes to the log). Untested on a phone. |
| 2026-12-04 | **Wide view: an object's place far from its world position is not drawn** (the maintainer: an enemy still shows wrong tiles now and then beyond the screen): besides a slot taken since the frame before, an object beyond the game's window is left out while its place (0x0D/0x0E) lies more than 16 pixels from its world position less the camera's (at most 8 for every object drawn in the 25 level runs; a slot's stale first frame lies further off). The view hashes of the demo and the first level are unchanged. |
| 2026-12-04 | **Smoothing: the objects' textures first** (the maintainer: Wario shown unsmoothed while climbing a ladder): the 2 ms a frame smooth the objects' missing textures before the background's, which a scrolling view brings by the row. Without the time limit the picture is the same (`tiles_cost`'s new picture hash, wherever the textures lie in the atlas). |
| 2026-12-05 | **More languages postponed** (the maintainer): the translations drawn over the game's text (German, Spanish, Italian, French) taken out again until it is settled from where their text comes; the way it worked is in M6e. |
| 2026-12-05 | **A SoundFont in the repository, music by instruments on by default** (the maintainer: in the repository): the instruments the game's map plays (7 programs, the drum kit's 4 keys) cut out of GeneralUser GS v2.0.3 (32 MB → 5 MB; its licence allows using it in software and changing it, and asks not to link its download files, so the converter and the page fetch nothing: the cut file is ours, built into the game module), by our `sf2-subset` (`rc_platform::sf2`); the audit holds it to its SHA-256 and refuses any other SoundFont. A SoundFont of the player's still takes its place. **(open)**: halving it (its samples at 22 kHz); effects told from music (layer 3). |
| 2026-12-05 | **The best times' blue checks continued in a wider view** (the maintainer): its tile is a frame texture where eight or more lie side by side in a row (the map's picture uses the same check a few at a time in its mountain, which a plain frame texture continued as purple bars beside the map: the maintainer's regression report); as the list scrolls over the rows that held it, the view keeps the texture last seen in rows of both parities while its cells still have its shape (dropped on a screen with the map, a blank one, or when the tile changes). |
| 2026-12-05 | **`view = window` follows a window taller than the screen too** (the maintainer: the shape adapted on resizing): the view grows in height at the screen's width instead of keeping 160 × 144 between bars, more of the level above and below; not while the touch pad is shown (a phone held upright keeps the room under the picture for it). A wider window was followed already, each frame. `RC_WINDOW_RESIZE` resizes the window in a scripted run to check it. |
| 2026-12-05 | **Bands across a screen without a map run on in a wider view** (the maintainer: the treasures' screen's top and bottom to the view's edges, the scroll as it is): a row repeating a few cells (at most 4) all across the screen continues by its period, a row between two such rows whose cells at each side are one continues with those; only where the map beside does not fit and no frame texture shows. And the frame texture is looked for two cells beyond the screen in the map too, so the map's bar (Select), which leaves one row of it on screen, has both rows' checks instead of black stripes. |
| 2026-12-04 | **The pause menu's checks continued in a wider view** (the maintainer: as on the other screens): its border tile is a frame texture now, so the red and green checks fill the view around the menu instead of bars. The view hashes of the demo and the first level are unchanged. |
| 2026-12-04 | **Smoothing in the background, with a cache; a fade's step stood in for** (the maintainer: smooth sprites ahead of need, in the browser too; fades rather first than last; a cache): prediction was measured first and given up (in the first level the plain sprites left were mostly a fade's steps, each new colours for one frame, and textures of sprites touching others, neither foreseeable). Instead the textures a frame's 2 ms leave are jobs for other threads: the window's `Pool` (every core but one, at most 8, on Android 4), the page's web workers running the player's own module (no shared memory needed), the objects' first and the newest first, older than 120 frames dropped. Until a job comes back a smoothed texture of the same shape (the patch's colour pattern) in colours at most 24 apart a channel stands in, so a fade shows its step before, smoothed, rather than plain tiles. Textures shown in more than one frame are kept (`tiles.cache`, deflated, keyed by FNV-1a of version, factor, tile and patch, at most 256 MiB; IndexedDB in the browser): a fade's steps, a frame each, are not worth the room. Without the time limit the picture is unchanged (`tiles_cost`'s picture hash). |
| 2026-12-04 | **Objects of several entries move as one between frames** (the maintainer: Wario not smooth when he moves): matching OAM entries by index gave Wario's parts each other's steps whenever his next animation frame ordered them otherwise (11.6 % of his moving frames: stalls, parts torn apart, 8-pixel slides while standing). The game module now names each entry's group with its place in the world (`Surroundings::anchors`: an object of the table by the entry it draws, Wario by WRAM 0xCA61/0xCA63 for the entries around him in his palette), and `view_steps` moves a group's entries by its step; entries of no group keep the index's. Objects by their world place, not their screen place (that missed 12 % against 1 %). |
| 2026-12-04 | **The map's object mark is no part of a block** (the maintainer: a ghost beyond the screen showed as a box until it came onto the screen; before, now and then a wrong tile where an enemy appears): a block byte's bit 7 marks an object still to be made, and the wider view drew the block with it, another block's tiles, wherever an object was not made yet or had been removed. The level test now compares every cell under the screen, from the map, with the background the game shows (77 million cells in the 25 levels; without the fix levels 8 and 9 fail). |
| 2026-12-04 | **A developer page in the menu, with a way into any level** (the maintainer: a submenu, ENABLED first, then a teleport into any level, then the time of day and START): the menu got pages (`Menu::lines`); ENABLED is a setting (`developer`), the level and the time of day only the page's. Going there is the level test's way, live: the save changed as the save editor does (`teleport::save_for`), the console started again with it (`Machine::reset`: a new bus and CPU, the host and the battery kept) and driven by A presses (`buttons_override`) while the host runs unpaced (`Host::hurry`) until the level's place is found; in the browser the frame call does the same over several calls. The game in progress is dropped (the save as written after). `RC_TELEPORT` does it headless. |
| 2026-12-04 | **Music played again by instruments: planned (M6d)** (the maintainer asked for the plan): the notes from the APU's register writes (generic) and from the sound engine's state (the game's, to tell songs, instruments and effects apart), played by `rustysynth` with a SoundFont into the same stream; per channel, so whatever is not understood (effects, Wario's voice, samples) stays the chip's. A setting, off by default; the SoundFont the player's unless a freely shippable one is found. Not started. |
