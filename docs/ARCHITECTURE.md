# Architecture

## Overview

```
 your cartridge dump         recompiler (Rust, recomp/)                       build (cargo, Rust only)
 ───────────────────         ─────────────────────────────────────            ──────────────────────────────
 Wario Land 3.gbc ─► identify ─► discover ─────► lift ─────► emit Rust ───►  generated/warioland3/*.rs
  (orig/, yours)    rc-manifest  rc-discover    rc-sm83     rc-emit-rust      + runtime/ + hw/ + platform/
                    rc-gb          ▲    ▲        → rc-ir                       + games/warioland3/ (shell)
                                   │    └── run traces (traces/, from the interpreter)       │
                  games/warioland3/game.toml (hash, seeds, hints)                            ▼
                                                                              native program (SDL3)

 end users (no compiler):  dump ─► recomp convert ─► Cranelift (rc-emit-native) ─► shell template + code blob
                           dump ─► converter page ─► WebAssembly (rc-emit-wasm) ─► browser player
```

The recompiler runs **ahead of time**. It finds the code in the pinned cartridge image, bank by bank, and turns
every function into native code. The program links that code against the runtime (CPU state, memory map, MBC5,
scheduler, interrupts, dispatcher, interpreter) and the hardware (PPU, APU, timer, DMA). At run time the game
reads its graphics, levels and music from the player's own ROM image. Nothing of the game is in this repository.

This follows TechnoMageRecomp (`../TechnoMageRecomp`): the same workspace, manifest, converter, templates, web
page and conventions. What differs:

| TechnoMageRecomp | WarioLand3Recomp | Why |
|------------------|------------------|-----|
| x86 PE executable, Win32/DirectX HLE | SM83 cartridge, the Color Game Boy's hardware replaced | the game |
| `rc-pe`, `rc-x86`, `rc-unpack`, `rc-media` | `rc-gb`, `rc-sm83` | the input is a ROM image, no installer |
| functions by address | functions by **(ROM bank, address)** | MBC5 maps one of 128 banks at `0x4000` |
| Bevy (wgpu, winit, cpal) | **SDL3** (`sdl3-sys`) | the maintainer's call; a 160×144 picture needs no 3D API |
| guest on its own thread, frames handed to Bevy | guest on the main thread, paced inside VBlank | no hand-over needed |
| HLE answers API calls | hardware caught up by cycle count | the guest talks to registers, not APIs |
| archive.org download | the player's own dump only | Nintendo's game, sold today |

## Pipeline (recomp/)

| Stage | Crate | Job |
|-------|-------|-----|
| identify | `rc-manifest`, `rc-gb` | Load `games/warioland3/game.toml`; match bytes by size and SHA-256; check the header (logo, checksums, MBC5, sizes) against what the manifest records. |
| discover | `rc-discover` | The code map by (bank, address). What the run traces executed first; then recursive descent from the reset, the vectors, the seeds and every entry found; in bank 0 the set of banks that can be mapped, from constant writes, the bank shadow variable and a summary per routine of the bank it leaves mapped; inline jump tables by hint. Unresolvable banks stay dynamic sites. Coverage report per bank, `codemap.json`. |
| lift, emit | `rc-sm83`, `rc-emit-rust` | Each decoded instruction as calls to `rc_abi::ops` (the interpreter's operations, cycle for cycle); functions by entry, blocks as `loop { match }`, eight shard crates, the dispatch table. Deterministic. Checked by the difftests (`runtime/difftest`) and by frame hashes against the interpreter. Later: `rc-ir` with `rc-emit-native` (Cranelift, M7) and `rc-emit-wasm` (M8). |
| convert | `rc-convert`, `rc-web` (M7, M8) | Without a compiler: dump → identify → discover (manifest + seeds) → Cranelift → shell template + code blob (+ the dump in `data/`), or WebAssembly into the browser's storage. |
| CLI | `rc-cli` (`recomp`) | `identify`, `info`; later `trace`, `discover`, `lift`, `convert`, `template`. |

## Runtime model (runtime/, crates `rc-runtime` and `rc-abi`)

- **State**: `rc_abi::Cpu`, `repr(C)` with fixed offsets (the code-generating back ends address its fields):
  A, B, C, D, E, H, L, the flags Z N H C as separate 0/1 bytes (packed only for `push af`), SP, PC, IME and the
  `ei` delay, the double speed flag, the mapped ROM bank, the cycle counter, the next event's deadline, and the
  read and write page tables.
- **Memory**: sixteen 4 KiB pages. A non-null page pointer is plain host memory as mapped now (ROM bank 0, the
  selected ROM bank, the VRAM bank, cartridge RAM when enabled, WRAM bank 0 and the selected WRAM bank); a null
  one sends the access to the runtime (writes to ROM are MBC5 register writes; page `0xF` holds echo RAM, OAM,
  I/O and HRAM). Bank switches change a page pointer, nothing else.
- **Cycles and events**: lifted code counts machine cycles as the interpreter does and compares `cycles` with
  `deadline` before every instruction (per block is M5); reaching it calls the service, which converts
  machine cycles to dots (4, or 2 in double speed), catches the PPU, timer, APU and DMA up, takes a due
  interrupt, lets `ei` take effect and computes the next deadline (now, if an interrupt is due).
- **Interrupts**: taken in `service` when IME is set and IE & IF is not zero: the current `pc` is pushed on the
  guest stack and the handler's lifted code is called as a host call; its `reti` returns there. `ei` takes
  effect one instruction late; writes to IE and IF and `ei`/`reti` end their block so a pending interrupt is
  seen at once.
- **`halt`**: jumps the clock to the deadline until an interrupt is pending (with the halt bug when IME is 0).
  `stop` performs the speed switch when KEY1 asks for it.
- **Calls and returns**: a guest `call` is a host call into the callee's lifted function; `ret` pops the guest
  return address into `pc` and returns. The caller then compares `pc` with its own continuation: equal, it
  goes on; different (the callee popped its return address, returned past inline data, jumped through a table),
  it returns as well, up to the dispatcher. Jumps into another function are host calls followed by the same
  check, and a depth limit returns to the dispatcher so endless chains cannot grow the host stack.
- **Dispatcher**: a loop that enters lifted code at (bank, `pc`). Every block start is an entry (a lifted
  function takes the block to start at), so any address the guest stack names can be resumed. Lookup: a small
  direct-mapped cache, then per-bank sorted tables; a miss runs the **interpreter** until execution reaches
  known code again, and records the address (`RC_TRACE=misses`). Code in RAM always runs interpreted (or by a
  native stand-in for a recognised routine such as the OAM DMA wait).
- **Interpreter**: the whole SM83, exact to the machine cycle for memory accesses. Before M3 it runs the game;
  afterwards it is the reference (difftests, frame comparisons) and the fallback.
- **Frames**: when the PPU enters VBlank (line 144) the runtime hands the finished picture to the platform
  (`Host::frame`), which shows it, returns the buttons and paces. In the browser the same call suspends the
  WebAssembly stack (JSPI) until the next animation frame.
- **Host services**: files (the battery RAM), clock, settings (`RC_*`), logging: `std` natively, the player's
  imports in the browser; nothing else touches `std::fs`, `std::time` or `std::env`.

## Hardware (hw/, crate `rc-hw`)

| Module | Job |
|--------|-----|
| `ppu` | Modes 2/3/0/1 with mode 3's length by scroll, window and objects; STAT and LYC interrupts; BG, window and up to ten objects a line with CGB attributes (bank, palette, flips, priority) and OPRI; eight BG and eight object palettes as RGB555 with a cache of final pixels. Rendered a line at a time when the runtime catches up; writes during mode 3 are logged with their dot and replayed within the line. |
| `dma` | OAM DMA (160 machine cycles, the bus restricted to HRAM), general HDMA (CPU stopped for the copy) and HBlank HDMA (16 bytes per HBlank). |
| `apu` | Square 1 (sweep), square 2, wave, noise; envelopes, lengths, the frame sequencer clocked from DIV; PCM12/PCM34; samples made at the host's rate through a band-limited step synthesis, once per frame or when a register is written. |
| `timer` | DIV and TIMA from one 16-bit counter, the falling-edge increments and the overflow delay. |
| `joypad`, `serial` | P1 from the host's buttons and its interrupt; serial transfers with the internal clock complete with `0xFF` (no partner). |
| `color` | RGB555 to `0x00RRGGBB`: raw or with the CGB LCD's colour correction (a 32768-entry table). |

## Platform (platform/, crate `rc-platform`)

A small API between the runtime and the host; nothing above it names SDL.

- `Host::frame(picture) -> Input` and `Host::audio(samples)`; `Options` (scale, full screen, integer scaling,
  vsync).
- **`sdl`** (every native system): one window; the picture as a 160×144 XRGB8888 streaming texture scaled by
  SDL's renderer with nearest sampling and letterboxing (or whole multiples); keyboard; Alt+Enter and F11 for
  full screen; pacing to 59.7275 frames a second. M6 adds gamepads, touch, the audio stream with rate control,
  the settings file and the picture options.
- **`null`**: no window, for scripted runs, tests and benchmarks.
- **Tiles as textures** (M6b, PLAN.md): with the PPU's tile layer on, the window draws the frame from SDL
  textures of the tiles in use (quads through `SDL_RenderGeometry` on an atlas) instead of the plain picture,
  so tiles can come from texture packs, the scaler or an outline font.
- SDL3 is linked from the system in development and built from source, statically, for CI and the templates
  (`sdl-static`). On Android SDL's own `SDLActivity` hosts the shell's `libmain.so`; on iOS SDL's UIKit
  backend runs it.

## Browser

As TechnoMageRecomp: the runtime and the hardware build for `wasm32-unknown-unknown` (`warioland3-web`) behind
plain exports for `web/player.js`; the game's code is a second module, made on the converter page by
`rc-emit-wasm` (`rc-web` in a worker) and linked through the player's function table. The page calls one frame
at a time: the machine stops at the frame's end and lifted code unwinds to the dispatcher, the next call
carries on at `pc` (no JSPI, no threads). The page puts the picture on a canvas, reads keyboard, gamepads and
touch, and feeds an `AudioWorklet`. The dump, the code and the battery RAM stay in the browser's storage
(OPFS).

## Games (games/warioland3/)

| File | Purpose |
|------|---------|
| `game.toml` | Manifest: the dump (size, hashes, header facts); discovery seeds and hints; later patches (options of ours as hooks at guest addresses). |
| `Cargo.toml`, `src/main.rs` | The shell: arguments, finding the dump (`orig/`, `data/` beside the program, `$RC_ROM`), the hash check, the window, the run. |
| `lifted/` (M3) | The shard crates the lifted Rust is built in (each includes its part of `generated/`). |
| `../warioland3-web/` | The browser player's runtime module. |

## Generated code (generated/, git-ignored)

`generated/warioland3/`: `codemap.json` from discovery, one Rust module per bank, the dispatch tables. Derived
from the game's code: **never committed**, never uploaded, never put into issues. Builds make it locally from
the player's own dump. The same holds for run traces (`traces/`).

## Repository layout

```
.github/workflows/   CI: audit, fmt/clippy/test, the wasm crates; later pages and release
Cargo.toml           the workspace
docs/                PLAN, ARCHITECTURE, DEVELOPMENT, TARGETS, RESEARCH
games/warioland3/    game.toml, the shell crate, later the lifted-code shards
games/warioland3-web/ the browser player's runtime module
hw/                  PPU, APU, timer, DMA, joypad, serial (crate rc-hw)
platform/            SDL3 window, null backend (crate rc-platform)
recomp/crates/       the recompiler and the `recomp` CLI
runtime/             memory map, MBC5, scheduler, interrupts, dispatcher, interpreter (rc-runtime);
runtime/abi/         what lifted code links against (rc-abi)
tools/               audit.sh, git hooks; later test-roms, build-web, build-android, icons
web/                 the converter page and the player (M8)
orig/                YOUR dump (git-ignored)
generated/           lifted Rust (git-ignored)
traces/              run traces (git-ignored)
```
