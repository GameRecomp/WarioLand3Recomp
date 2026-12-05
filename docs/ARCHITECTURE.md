# Architecture

<img src="../tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

## Overview

```
 your cartridge dump        recompiler (Rust, recomp/)                         build (cargo, Rust only)
 ───────────────────        ─────────────────────────────────────              ─────────────────────────────
 Wario Land 3.gbc ─► identify ─► discover ─────► rc-sm83 ─► rc-emit-rust ───►  generated/warioland3/*.rs
  (orig/, yours)    rc-manifest  rc-discover     decode                        + runtime/ + hw/ + platform/
                    rc-gb          ▲    ▲                                      + games/warioland3/ (shell)
                                   │    └── run traces (traces/, from the interpreter)        │
                 games/warioland3/game.toml + seeds.txt (hash, seeds, hints)                  ▼
                                                                               native program (SDL3)

 end users (no compiler):  dump ─► recomp convert ─► rc-emit-native (Cranelift) ─► shell template + code blob
                           dump ─► converter page ─► rc-emit-wasm (rc-web) ─────► browser player (+ OPFS)
```

The recompiler runs **ahead of time**. It finds the code in the pinned cartridge image, bank by bank, and turns
every function into native code. The program links that code against the runtime (CPU state, memory map, MBC5,
clock, interrupts, dispatcher, interpreter) and the hardware (PPU, APU, timer). At run time the game reads its
graphics, levels and music from the player's own ROM image. Nothing of the game is in this repository.

This follows TechnoMageRecomp (`../TechnoMageRecomp`): the same workspace, manifest, converter, templates, web
page and conventions. What differs:

| TechnoMageRecomp | WarioLand3Recomp | Why |
|------------------|------------------|-----|
| x86 PE executable, Win32/DirectX HLE | SM83 cartridge, the Color Game Boy's hardware replaced | the game |
| `rc-pe`, `rc-x86`, `rc-unpack`, `rc-media` | `rc-gb`, `rc-sm83` | the input is a ROM image, no installer |
| functions by address | functions by **(ROM bank, address)** | MBC5 maps one of 128 banks at `0x4000` |
| Bevy (wgpu, winit, cpal) | **SDL3** (`sdl3-sys`) | the maintainer's call; a 160×144 picture needs no 3D API |
| guest on its own thread, frames handed to Bevy | guest on the main thread, paced inside VBlank | no hand-over needed |
| browser: JSPI suspends the guest | browser: one frame per call, lifted code unwinds | nothing a browser may lack (decision log) |
| HLE answers API calls | hardware caught up by cycle count | the guest talks to registers, not APIs |
| archive.org download | the player's own dump only | Nintendo's game, sold today |

## Pipeline (recomp/)

| Stage | Crate | Job |
|-------|-------|-----|
| identify | `rc-manifest`, `rc-gb` | Load `games/warioland3/game.toml` (and `seeds.txt`); match bytes by size and SHA-256; check the header (logo, checksums, MBC5, sizes) against what the manifest records. |
| decode | `rc-sm83` | The 512 opcodes (with `CB`): length, operands, cycles, control flow; shared by discovery, the back ends and `recomp disasm`. |
| discover | `rc-discover` | The code map by (bank, address). What the run traces executed first; then recursive descent from the reset, the vectors, the seeds and every entry found; in bank 0 the set of banks that can be mapped, from constant writes, the bank shadow variable and a summary per routine of the bank it leaves mapped; inline jump tables by hint (`rst $28`), ended where code turns out to start. Unresolvable banks stay dynamic sites. Coverage report per bank, `codemap.json`. |
| emit Rust | `rc-emit-rust` | Each decoded instruction as calls to `rc_abi::ops` (the interpreter's operations, cycle for cycle); functions by entry, blocks as `loop { match }`, every block start an entry; eight shard crates, the dispatch table. Deterministic. |
| emit native | `rc-emit-native` | Cranelift: the same functions as a position-independent blob for `x86_64-sysv`, `x86_64-windows`, `arm64-linux`, `arm64-apple`, `arm64-windows`; control flow, cycles, the deadline check and the common instructions inline, the rest through the runtime's helpers (`exec` runs one instruction as the interpreter does). |
| emit WebAssembly | `rc-emit-wasm` | wasm-encoder: a module importing the player's memory, function table and helpers; a function's blocks as `br_table` cases in a loop; the common instructions inline; the entries in the custom section `rc.entries`. |
| convert | `rc-convert`, `rc-web` | Without a compiler (`rc_convert::code`, the manifest and seeds built in): dump → identify → discover → Cranelift → shell template + code blob as zip, AppImage, signed APK, IPA or Switch `.nro` (the code in the program's own section, the dump in its RomFS: `rc_convert::nro`); or the WebAssembly code module. `rc-web` is the same for the page's worker, built for wasm32. |
| CLI | `rc-cli` (`recomp`) | `identify`, `info`, `discover`, `lift`, `seeds` (trace entries into `seeds.txt`), `native`, `wasm`, `template`, `convert`, `disasm`. |

There is no IR between decoding and the back ends (decision log): each back end turns `rc-sm83`'s
instructions into its own code, and the difftests hold all three to the interpreter. `rc-ir` is an empty crate
kept for block-level optimisations (flag liveness, cycle batching) should a slower target need them (M5).

## Runtime model (runtime/, crates `rc-runtime` and `rc-abi`)

- **State**: `rc_abi::Cpu`, `repr(C)` with fixed offsets (the native and WebAssembly back ends address its
  fields): A, B, C, D, E, H, L, the flags Z N H C as separate 0/1 bytes (packed only for `push af`), IME and
  the `ei` delay, the double speed flag, SP, PC, the mapped ROM bank, the cycle counter, the next event's
  deadline, the read and write page tables, the machine context and the helper table.
- **Memory**: sixteen 4 KiB pages. A non-null page pointer is plain host memory as mapped now (ROM bank 0, the
  selected ROM bank, the VRAM bank, cartridge RAM when enabled, WRAM bank 0 and the selected WRAM bank); a null
  one sends the access to the bus (writes to ROM are MBC5 register writes; page `0xF` holds echo RAM, OAM,
  I/O and HRAM). Bank switches change a page pointer, nothing else.
- **Access timing**: an instruction's memory accesses come on their own machine cycles, as in the interpreter.
  The bus sees an access at the start of its cycle (the hardware caught up to the cycle before), while
  interrupts are taken at the end of the instruction; mooneye's tests tell the two apart
  (docs/RESEARCH.md, "Hardware accuracy").
- **Cycles and events**: lifted code counts machine cycles as the interpreter does and compares `cycles` with
  `deadline` before every instruction (exact first; per block would be M5's). Reaching it calls the service
  (`machine::service`), shared by the interpreter and every back end: machine cycles become dots (4, or 2 in
  double speed), the PPU, timer and serial port catch up, a due interrupt is entered, `ei` takes effect, and
  the next deadline is set (now, when an interrupt can be taken). I/O accesses catch the hardware up only when
  an event fell due; the APU is caught up once a frame and when its registers are touched.
- **Interrupts**: entered in the service when IME is set and IE & IF is not zero: the current `pc` is pushed
  (the vector chosen after the high byte, so a push onto IE cancels it, as the hardware does) and `pc` set to
  the vector; the handler runs as any other code, and its `reti` returns through the dispatcher.
- **`halt`**: jumps the clock to the deadline until an interrupt is pending (with the halt bug when IME is 0).
  `stop` performs the speed switch when KEY1 asks for it.
- **Calls and returns**: a guest `call` is a host call into the callee's lifted function; `ret` pops the guest
  return address into `pc` and returns. The caller then compares `pc` with its own continuation: equal, it
  goes on; different (the callee popped its return address, returned past inline data, jumped through a table),
  it returns as well, up to the dispatcher. Jumps into other functions, `jp hl` and everything unexpected set
  `pc` and return to the dispatcher; the host stack never holds a frame the guest abandoned.
- **Dispatcher** (`lifted::run_call`): enters lifted code at (bank, `pc`) through one table of every block
  start (Rust, native and WebAssembly entries alike); where there is none (RAM code, or ROM code the
  discovery missed) the **interpreter** runs an instruction and the loop asks again. Misses in ROM are counted
  (`RC_TRACE=misses`).
- **Interpreter** (`interp`): the whole SM83, exact to the machine cycle for memory accesses. The reference
  (difftests, frame comparisons) and the fallback; it also runs the game alone (`RC_MODE=interp`, and when the
  shell is built without `generated/`).
- **Frames**: when the PPU enters VBlank (line 144) the machine hands the finished picture, its tile layer and
  the wider view (when asked for) to the host (`Host::frame`), which shows it, returns the buttons and paces.
  The battery RAM is saved when the game disables cartridge RAM after writing it, a second after the last
  write, and at exit.
- **Surroundings** (`machine::Surroundings`): a game module may say where the screen is in its world and give
  the world's cells, for the wider view (M6c); Wario Land 3's is in `games/warioland3/src/wide.rs`. A screen
  without such a map (the title, menus) is continued from its own background where that fits
  (`machine::ScreenFill`: the BG map to the sides, the top and bottom rows' commonest cell above and below).
  Every line is continued with its own scroll, as the PPU kept it, so raster effects run on; the bars
  stay empty (no object, no tile).
- **Watched calls** (`bus::CallWatch`): lifted and native code call the game's routines directly, so a game
  module that wants to know of a call (Wario Land 3's rumble: its sound effects) names the ROM bank the call
  maps through the MBC and the return addresses on the stack then; that write goes through the runtime in
  every back end. The module gets the calls each frame (`Surroundings::rumble`) and the host rumbles
  (`Host::rumble`).
- **Rewind** (`rewind::History`, while `Host::rewind` is on): at the end of every frame, as VBlank begins
  and after the buttons for the next frame are set, the machine keeps its state: the CPU's registers, the
  bus's state (its registers, the timer, the clock, the PPU's `PpuState`, the APU with its notes' decoder;
  `rc_hw::state_of!` copies the fields) and the memory (`Bus::ram`: VRAM, WRAM, cartridge RAM), the newest
  whole and each older one as the XOR with the next newer, equal runs left out. While `Input::rewind` is
  held, a frame's end drops the newest state and asks for the one before it; the run stops, lifted code
  unwinds, `machine::rewound` puts the state back (the page tables pointed again) and finishes the service
  it was taken in, and the frame runs again from there: the frame shown is the game's own. Silent, no
  rumble or saving meanwhile.

## Hardware (hw/, crate `rc-hw`)

| Module | Job |
|--------|-----|
| `ppu` | Driven lazily from one mode change to the next: modes 2/3/0/1 (mode 3 from dot 84, its length by scroll and objects), STAT and LYC interrupts (the LY=LYC bit kept while the screen is off, VBlank's mode-2 STAT interrupt four dots early, no OAM search on the first line after switching on); BG, window and up to ten objects a line with CGB attributes (bank, palette, flips, priority) and OPRI; eight BG and eight object palettes as RGB555 with a cache of final colours. A line is drawn as mode 3 ends; a register written inside mode 3 first draws the pixels before the write. |
| `apu` | Square 1 (sweep), square 2, wave, noise; envelopes, lengths, the frame sequencer clocked from DIV; PCM12/PCM34, NR52. Samples at 48 kHz, each the average of the output over its period, then a high-pass filter. On request a tap of its register writes with their dots, a mask that leaves channels out of the mix, and a `music` decoder fed every write as it happens. |
| `music` | Notes from the register writes (M6d): per channel a trigger's note at its frequency's key, bends, chords from arpeggios, the envelope's loudness, the ends (envelope, length, DAC, power, the next trigger), the timbre (duty, the wave's harmonics, the noise's clock), panning and master volume; what it cannot place stays the chip's, so the mute mask follows each note. |
| `timer` | DIV and TIMA from one 16-bit counter in closed form between catch-ups: the falling-edge increments (also those a TAC or DIV write causes) and the overflow's reload a cycle later, which wins over a TIMA write in that cycle. |
| `color` | RGB555 to `0x00RRGGBB`: raw or with the CGB LCD's colour correction (a 32768-entry table). |
| `tiles` | The tile layer: for every pixel the BG or window tile and texel, and the object's over it; tiles identified by their 16 bytes and four colours. Recorded only when switched on. |
| `wide` | A view larger than the screen: the picture as it is in the middle (at a level's side off it, the view kept inside the room: `screen_place`), around it the cells a game's surroundings give (in the PPU's tiles and colours), objects that cross the screen's edge and those a game module reads beyond it from the game's object table, bars where there is no map. |

The bus in the runtime owns what touches memory: MBC5, OAM DMA (the bytes copied at once, OAM held from the
CPU for a start cycle and 160 more), general and HBlank HDMA (the CPU stalled for the copy), the joypad (and
its interrupt), the serial port (transfers with the internal clock end with `0xFF`: no partner), KEY1, SVBK,
VBK and the undocumented `FF72..FF77`. The CPU's OAM accesses are refused in modes 2 and 3.

## Platform (platform/, crate `rc-platform`)

A small API between the runtime and the host; nothing above it names SDL.

- `Host::frame(picture, tiles, wide) -> Input`, `Host::audio(samples)`, `Host::view()` (the size of a wider
  view, when wanted), `Host::music_channels()` and `Host::music(events)` (the channels instruments play, the
  notes for the next samples, each at its sample); `Options` (title, settings, the pack and dump folders, the
  game's instrument map); `user_dir()`.
- **`music`** (M6d, `music = instruments`): the notes to MIDI messages by an instrument map (the game's
  `assets/music/<game>.toml`, or `music/instruments.toml`), played by `rustysynth` from the player's SoundFont
  (`music/*.sf2` in the user directory or a pack), else the game's built-in one (`Options::soundfont`,
  `assets/music/GeneralUser-GS-subset.sf2`, cut by `rc_platform::sf2`) at the notes' samples and mixed into the chip's (soft-clipped);
  `RC_MUSIC_MIDI` writes them as a MIDI file, `RC_WAV` the sound.
- **`sdl`** (every native system): one window; the picture as a 160×144 XRGB8888 streaming texture scaled by
  SDL's renderer with nearest sampling, letterboxed or in whole multiples; keyboard, gamepads (SDL's mapping
  database, hot plug), touch (an on-screen pad, `touch`); the sound as an audio stream whose playback rate
  follows its queue; pacing by vsync near 60 Hz, else by the clock; full screen; colour correction and frame
  blending; `RC_INPUT` and `RC_WINDOW_SHOT` for tests.
- **`null`**: no window, for scripted runs (`RC_INPUT`), screenshots (`RC_SCREENSHOT`), the wider view
  (`RC_VIEW`), tests and benchmarks.
- **`settings`**: `WarioLand3Recomp.cfg` in the user directory, written with the defaults and explanations on
  the first start.
- **Tiles as textures** (`tiles`, M6b): with the PPU's tile layer on, the window draws the frame from SDL
  textures of the tiles in use (quads through `SDL_RenderGeometry` on an atlas of 64 × 64 slots) instead of
  the plain picture, so tiles can come from texture packs, OmniScale (`omniscale`, from SameBoy, at the
  factor the picture is shown at; whole tiles smoothed with their surroundings, so without seams, as many a
  frame as 2 ms allow, the objects' first) or an outline font (ab_glyph). The rest go out as jobs
  (`background`): the window's worker threads (`Pool`) or the page's web workers (`web/tile-worker.js`, the
  player's module again) smooth them, or read them from the cache of textures shown before (`tiles.cache` in
  the user directory, IndexedDB in the browser), and hand them back to the atlas; meanwhile a smoothed
  texture of the same shape in colours close by stands in (a fade's step before), recoloured to the frame's
  colours, else the tile plain. A
  frame's quads are prepared once and drawn again, moved, for the pictures between frames.
- **Wider views** (M6c): with `view` or `zoom` set the window asks for a wider view and draws it, the tiles
  (when on) over its middle; with `interpolate` it carries an 8-pixel margin and moves the view along the
  camera's step between two frames, and each object along its own: the screen composed again four times
  finer (`Objects::compose_scaled`), or with tiles as textures each object's quads moved (its OAM index
  rides in the object layer's pixels, `rc_hw::tiles::pack_object`). At 60 Hz each frame is drawn once,
  half way from the frame before; on a faster display a picture each refresh.
- SDL3 is linked from the system in development and built from source, statically, for CI and the templates
  (`sdl-static`). On Android SDL's own `SDLActivity` hosts the shell's `libmain.so`; on iOS SDL's UIKit
  backend runs it, and the game's code is written into the program's `__TEXT,__rcode` section.
- **The Switch** (homebrew, `platform/src/horizon.rs`, `tools/build-switch`): Rust's std for a target of our
  own (`switch/aarch64-nintendo-switch-newlib.json`: aarch64, `os = horizon`, `env = newlib`, no ELF TLS,
  panics abort), built from source by a pinned nightly over devkitA64's newlib, which libnx backs with
  the system's threads, the SD card and clocks; std's libc patched for aarch64 Horizon; `getrandom` and
  `sysconf` written here. The shell is a static library whose `main` libnx's start calls; SDL3 with the
  sdl3-switch backend (GLES 2 over Mesa, libnx's audio and pad) is linked by devkitA64's gcc, elf2nro
  makes the `.nro`. Homebrew gets no executable memory, so the game's code runs from a 16 MiB section in
  the program's own text segment (`.text.rcode`, marked `RCSPACE`), which the converter fills
  (`rc_convert::nro`, the same directory as iOS's); the dump and the licences are the RomFS of the
  `.nro`'s asset section, mounted as `romfs:`. The Linux ARM64 code runs unchanged (AAPCS64, no system
  calls in it). Saves, settings and `log.txt` (the program's output) in `sdmc:/switch/WarioLand3Recomp/`.

## Browser

As TechnoMageRecomp: the runtime and the hardware build for `wasm32-unknown-unknown` (`warioland3-web`) behind
plain exports for `web/player.js`; the game's code is a second module, made on the converter page by
`rc-emit-wasm` (`rc-web` in a worker) and linked through the player's function table. The page calls one frame
at a time: the machine stops at the frame's end and lifted code unwinds to the dispatcher, the next call
carries on at `pc` (no JSPI, no threads). What the window does around the game, the module does for the page
too (`shell.rs`): the settings file and the menu, the wider view, the smoothing between frames, the tiles as
textures from the atlas both share (`rc_platform::atlas`: slots, uploads, quads). It lays out each picture for
the page's size; the page draws it with WebGL 2 (a picture, the atlas's quads, the menu), reads keyboard,
gamepads and touch, and feeds an `AudioWorklet`. The dump, the code and the save (`WarioLand3.json`, as the window's) stay in the browser's
storage (OPFS). The wider views and the tile textures are the window's only, not the page's.

## Games (games/warioland3/)

| File | Purpose |
|------|---------|
| `game.toml` | Manifest: the dump (size, hashes, header facts); discovery hints (`inline_tables`, `bank_shadow`, the seeds file). |
| `seeds.txt` | Entry points from run traces (`recomp seeds`), addresses only: the converter's discovery needs no traces. |
| `src/lib.rs`, `src/main.rs` | The shell: arguments, finding the dump (`orig/`, `data/` beside the program, `$RC_ROM`, Android's assets, the Switch's RomFS), the hash check, the code (lifted Rust built in, a native blob from `data/`, `RC_CODE`, or the iOS or Switch section), the window, saves, the run. |
| `src/wide.rs` | The level surroundings for the wider view (the block map in cartridge RAM, the block tables in WRAM). |
| `build.rs`, `lifted/` | Includes `generated/` when present (eight shard crates), warns when the manifest changed since the lift. |
| `../warioland3-web/` | The browser player's runtime module. |

## Generated code (generated/, git-ignored)

`generated/warioland3/`: `codemap.json` from discovery, the Rust shards and the dispatch table, and what
`recomp native` and `recomp wasm` write (a code blob per target, `code.wasm`). Derived from the game's code:
**never committed**, never uploaded, never put into issues. Builds make it locally from the player's own dump.
The same holds for run traces (`traces/`).

## Repository layout

```
.github/workflows/   ci.yml (audit, fmt/clippy/test, wasm, the wasm difftest), templates.yml (every shell
                     template, the Switch's in devkitPro's container), release.yml and pages.yml
                     (both call templates.yml)
Cargo.toml           the workspace
android/             the APK's manifest (SDL's activity, the shell as libmain.so)
docs/                PLAN, ARCHITECTURE, DEVELOPMENT, TARGETS, RESEARCH
games/warioland3/    game.toml, seeds.txt, the shell crate, the lifted-code shards
games/warioland3-web/ the browser player's runtime module
hw/                  PPU, APU, timer, colours, tile layer, wider view (crate rc-hw)
platform/            SDL3 window, null backend, settings, tiles, atlas, background smoothing and its cache,
                     OmniScale, menu, touch (rc-platform)
platforms.json       the systems the converter builds for
switch/              the Switch's Rust target, its pinned nightly and the libc patch (tools/build-switch)
recomp/crates/       the recompiler, the converter and the `recomp` CLI
runtime/             bus (memory map, MBC5, DMA, I/O), clock, machine, interpreter, dispatcher (rc-runtime)
runtime/abi/         what lifted code links against (rc-abi)
runtime/difftest/    every instruction form, lifted, native and WebAssembly against the interpreter
tools/               audit.sh, hooks, test-roms, compare-runs, build-web, build-android, build-switch,
                     play-node.mjs, difftest-wasm.mjs, test-web.mjs, icons
web/                 the converter page and the player
orig/                YOUR dump (git-ignored)
generated/           lifted code (git-ignored)
traces/              run traces (git-ignored)
```
