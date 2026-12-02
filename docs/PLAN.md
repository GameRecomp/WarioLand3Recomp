# Plan

## Goals

1. **Wario Land 3 runs natively** from the player's own cartridge dump: *Wario Land 3* (Nintendo, 2000, Game
   Boy Color), the one ROM sold worldwide, `Wario Land 3 (World) (En,Ja)` ([TARGETS.md](TARGETS.md)). The
   game's code is translated ahead of time ("static recompilation") into native code; around it runs a
   replacement for the Color Game Boy's hardware. No emulator core and no interpreter on the hot path.
2. **Platforms as TechnoMageRecomp: Windows and Linux (x86-64 and ARM64), macOS, Android, iOS and the browser.**
   `platforms.json` lists them; the converter (CLI and page) builds a package for each.
3. **Our code is Rust only.** The recompiler, the runtime, the hardware, the platform layer, the converter and
   the lifted game code are Rust. No C, C++, assembly or Java sources in the repository; `tools/audit.sh`
   refuses them.
4. **SDL3 is the platform** (window, renderer, input, gamepads, touch, audio) on every native system, through
   its C API (`sdl3-sys`) behind a thin layer of our own (`platform/src/sdl.rs`). In the browser the page is the
   host (`web/player.js`), as in TechnoMageRecomp.
5. **Performance as good as we can make it** (section "Performance"): native code from both `rustc` and
   Cranelift, cycles counted per block, the hardware caught up lazily, idle time skipped, memory accesses
   resolved at lift time where the address is known. Measured, not assumed.
6. **Same architecture and tooling as TechnoMageRecomp**: the workspace, the manifest, the converter with CLI and
   browser page, the shell templates, CI and packaging, the audit and the hooks, the conventions.
7. **Faithful.** The game logic is the original code, frame for frame: the lifted program and the runtime's
   interpreter must produce the same pictures from the same input (the main test). Additions (scaling, colour
   correction, fast forward, gamepads, touch) are options of their own, decided one by one.

Non-goals: shipping or downloading the ROM (Nintendo's game, sold today: unlike TechnoMage there is no
abandonware download, the player brings the dump); other releases until their hashes are known; the Game Boy
link cable and the infrared port beyond what the game needs to run; save states (section "Open questions").

## Starting point

| Piece | Source | Work here |
|-------|--------|-----------|
| Workspace, conventions, audit, hooks, CI layout | TechnoMageRecomp (`f22fa90`) | taken over in M0, renamed; the audit refuses cartridge files |
| `rc-manifest` | TechnoMageRecomp | **rewritten**: ROM dumps by hash and header facts, discovery seeds as (bank, address) |
| `rc-gb` | – | **new**: cartridge header, checksums, banks |
| `rc-sm83`, `rc-ir`, `rc-discover` | – | **new**: the SM83 has nothing in common with x86; discovery must follow ROM banks |
| `rc-emit-rust`, `rc-emit-native` (Cranelift), `rc-emit-wasm` | TechnoMageRecomp's design | **new back ends on the new IR**; the blob format, targets and loading taken over |
| `rc-convert` (zip, AppImage/SquashFS, APK, Mach-O section, IPA), `rc-web` | TechnoMageRecomp | taken over in M7/M8; the templates carry SDL3 |
| runtime: bus, MBC5, scheduler, interrupts, dispatcher, interpreter | – | **new** (`rc-runtime`, `rc-abi`) |
| hardware: PPU, APU, timer, DMA/HDMA, joypad, serial | – | **new** (`rc-hw`) |
| platform | TechnoMageRecomp's Bevy layer | **new on SDL3** |
| web page, worker, player | TechnoMageRecomp | taken over in M8: no download, a file picker; a 2D canvas instead of WebGL Direct3D |

The cartridge, measured from the dump ([RESEARCH.md](RESEARCH.md)): 2 MiB in 128 banks of 16 KiB, MBC5 with
32 KiB of battery-backed RAM, CGB only (`0xC0`), entry `nop; jp 0150`, header and global checksums correct.

## Order of work

```
 M0 ─ M1 interpreter + hardware (game playable, slowly) ─ M2 find the code ─ M3 lift ─ M4 in game ─ M5 speed ─ M9
                                       └──────────── M6 platform polish (from M1 on, in parallel) ──────┘   │
                                                                     M7 converter ─ M8 browser ─────────────┘
```

M1 comes first and is the backbone: an exact interpreter with the whole Color Game Boy around it plays the
game before a line is lifted, gives the run traces discovery needs, and is the reference every later step is
checked against (difftests, frame comparisons).

## Milestones

Status: ✅ done · 🔶 in progress · ⬜ not started

| #  | Milestone | Status | Exit criterion |
|----|-----------|--------|----------------|
| M0 | Foundation | 🔶 | Plan and docs; workspace builds (stubs), also for `wasm32-unknown-unknown`; the manifest pins the dump; `recomp identify`/`info`; audit, hooks, CI; the shell opens an SDL3 window. |
| M1 | Interpreter and hardware | ⬜ | The SM83 interpreter and the whole CGB (PPU, APU, timer, MBC5, DMA/HDMA, double speed) in the runtime; the test ROMs below pass; Wario Land 3 boots and plays its first level interpreted in the SDL3 window, with sound and saving. |
| M2 | Find the code | ⬜ | `recomp discover`: a code map by (bank, address) with bank tracking, far-call and jump-table hints; together with run traces of a playthrough 100 % of executed ROM code is in the map. |
| M3 | Lift and build | ⬜ | `rc-sm83` semantics and `rc-ir`; difftests of every instruction form against the interpreter; `rc-emit-rust` output compiles warning-free in shards; the lifted program runs the intro with the interpreter as fallback. |
| M4 | In game | ⬜ | The game plays through lifted; no interpreter fallback in ROM code during a playthrough (misses logged and seeded); scripted runs give the same frames lifted and interpreted. |
| M5 | Performance | ⬜ | The measures in "Performance" in place and measured; a frame's guest work well under a millisecond natively in release builds (to be set against M1's measurements). |
| M6 | Platform | ⬜ | SDL3: gamepads, touch, sound with rate control, full screen, scaling and colour options, the settings file, saves in the user directory; checked on Windows, Linux, macOS. |
| M7 | Converter and native platforms | ⬜ | `rc-emit-native` (Cranelift); `recomp convert --system <s>` and the shell templates for Windows, Linux (x86-64, ARM64), macOS, Android, iOS, SDL3 linked statically; each package starts and plays. |
| M8 | Browser | ⬜ | `rc-emit-wasm`, the player (`warioland3-web`, `web/player.js`), the converter page (the player's file, every system of `platforms.json`); plays in Chrome and Firefox. |
| M9 | Release v1.0 | ⬜ | Played through on every system; release notes; tag. |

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
- [ ] CI green on GitHub
- [ ] Icon (`tools/icons/warioland3.svg`, a drawing of our own: no Nintendo artwork)
- [ ] `CMakeLists.txt` + `.vscode/` as the optional IDE front end (as TechnoMageRecomp), once there is
      something to lift and debug

### M1 – Interpreter and hardware

- [ ] `rc-sm83::decode`: the 512 opcodes (with `CB`), lengths, operands, cycle counts; shared with discovery
- [ ] `rc-runtime::interp`: the SM83 by machine cycle where it matters (memory accesses at their cycle in the
      instruction), `halt` (and its bug), `stop` (speed switch), `ei` delay, `daa`
- [ ] `bus`: page tables, OAM, I/O, HRAM, the echo area, CGB WRAM banks (SVBK), VRAM banks (VBK)
- [ ] `mbc5`: ROM bank low/high, RAM bank and enable; battery RAM to `<user dir>/WarioLand3.sav` (32 KiB, the
      raw format other programs read), written when the game disables RAM and on exit
- [ ] `sched` and `irq`: cycles in dots, double speed, the next event's deadline, IE/IF/IME, `halt` skipping
- [ ] `rc-hw::ppu`: modes and timing (mode 3 length by scroll, window, objects), STAT and LYC interrupts,
      BG/window/objects with CGB attributes and priorities, palettes (BCPS/BCPD/OCPS/OCPD), OPRI;
      a line rendered when the runtime catches up, mid-line writes replayed at their dot
- [ ] `dma`: OAM DMA, general and HBlank HDMA (CPU stalled for its cycles)
- [ ] `timer`, `joypad`, `serial` (no partner), KEY1, the undocumented `FF72..FF77`
- [ ] `apu`: four channels, frame sequencer from DIV, wave RAM, PCM12/PCM34, NR52; a band-limited resampler
      to 48 kHz
- [ ] Test ROMs (fetched by `tools/test-roms`, pinned by hash, never committed): Blargg's `cpu_instrs`,
      `instr_timing`, `mem_timing`, `halt_bug`, `cgb_sound`; mooneye-test-suite (acceptance subset for CGB);
      `cgb-acid2`; results as ignored tests in CI-like runs (`cargo test -- --ignored`)
- [ ] The game boots, plays the first level, sound, saving: interpreted, in the SDL3 window
- [ ] Scripted runs: `RC_INPUT` (buttons at frames), `RC_FRAMES`, `RC_SCREENSHOT` (PNG), a frame hash log
      (`RC_FRAMEHASH`) for comparisons
- [ ] `recomp trace` / `RC_TRACE=blocks`: every (bank, address) the interpreter enters and every indirect
      target, written to `traces/` for M2

### M2 – Find the code

- [ ] Recursive descent from `0x0100`, the `rst` vectors and the interrupt vectors, bank 0 and banked code
      kept apart: a function is (bank, address)
- [ ] The MBC5 bank register as an abstract value: constant writes to `0x2000..0x3000`, the game's bank switch
      and far call routines (manifest hints: which registers carry bank and address), bank restored on return
- [ ] Jump tables: `rst` dispatchers with an inline table, `jp hl` after a table read; data after calls
      (inline arguments) where the game uses them
- [ ] Run traces folded in (`recomp discover --trace traces/*.txt`); the seeds the manifest needs written out
- [ ] Code executed from RAM identified (the OAM DMA routine in HRAM, anything copied to WRAM): the
      interpreter keeps those, or a recognised routine gets a native stand-in
- [ ] Coverage report per bank (code, data, unknown) and `codemap.json`, deterministic

### M3 – Lift and build

- [ ] `rc-ir` (8/16-bit values, the four flags apart, memory accesses with their known region, cycle counts)
- [ ] `rc-sm83::sem` for every form; flag liveness so dead flag computations vanish
- [ ] Difftests: each form lifted and interpreted from random states, compared (all Rust: no reference CPU
      needed)
- [ ] `rc-emit-rust`: a function per entry, blocks as `loop { match }`, every block start enterable, a module
      per bank, the dispatch tables; shard crates by size so `cargo` builds them in parallel
- [ ] `games/warioland3` includes `generated/` when present (a `build.rs`, the stale-lift check as
      TechnoMageRecomp); without it the shell runs the interpreter
- [ ] The lifted program runs the intro and the title screen

### M4 – In game

- [ ] A playthrough lifted, misses logged (`RC_TRACE=misses`) and seeded until there are none in ROM code
- [ ] Frame-hash comparison lifted against interpreted over long scripted runs (identical, or the difference
      explained)
- [ ] Saving and loading (battery RAM), all game modes (map, levels, music box, the day/night cycle, the
      ending)

### M5 – Performance

- [ ] Benchmarks: `--bench N` (headless, unpaced, frames a second) for interpreter, Rust and Cranelift code;
      kept in `docs/RESEARCH.md` per change
- [ ] Every item of "Performance" below in place, measured one by one

### M6 – Platform

- [ ] Gamepads (SDL3 gamepad API: the mapping database, hot plug, Nintendo or Xbox layout), rumble not needed
- [ ] Touch: a directional pad and A, B, Start, Select drawn over or beside the picture (Android, iOS, tablets)
- [ ] Sound: an `SDL_AudioStream` at 48 kHz, fed after every frame; dynamic rate control (the resampling
      ratio nudged by the queue's fill) so pacing by the display and sound never drift apart
- [ ] Pacing: by vsync when the display runs near 60 Hz (rate control absorbs 59.73 against 60), else by the
      clock; fast forward (Tab)
- [ ] Picture options: scale (integer or fit), colour correction (the CGB LCD's curve, a 32768-entry table),
      frame blending (for effects that flicker), kept in `WarioLand3Recomp.cfg` in the user directory
- [ ] Key bindings in the settings file; a small overlay menu (open)
- [ ] Windows, Linux, macOS checked by hand

### M7 – Converter and native platforms

- [ ] `rc-emit-native`: Cranelift for `x86_64-sysv`, `x86_64-windows`, `arm64-linux`, `arm64-apple`,
      `arm64-windows`; position-independent blobs (helpers through a table), TechnoMageRecomp's format
- [ ] `rc-runtime::native`: blobs mapped executable; iOS reads them from the shell's own `__TEXT,__rcode`
- [ ] `rc-convert` taken over: templates, zip, AppImage (SquashFS of our own), app bundle, APK, IPA
- [ ] Shell templates built by CI with SDL3 linked statically: Windows (x86-64, ARM64), Linux (x86-64, ARM64,
      on the oldest Ubuntu runners), macOS (universal), iOS, Android (below)
- [ ] Android: SDL3's `SDLActivity` (Java from SDL's own source, compiled by CI into the template's
      `classes.dex`; nothing Java in this repository), the shell as `libmain.so`, arm64-v8a and x86_64
- [ ] `recomp convert ROM --system <s>` and `recomp template` as in TechnoMageRecomp; the ROM goes into the
      package's `data/` (the player's own copy, on the player's machine)

### M8 – Browser

- [ ] `rc-emit-wasm`: the code module, the runtime's memory and `Cpu` imported
- [ ] `warioland3-web`: the runtime and the hardware for `wasm32-unknown-unknown`, plain imports (`rc_js`)
- [ ] `web/player.js`: the guest as a JSPI coroutine that gives way at every frame; the picture on a 2D canvas
      (`putImageData`, `image-rendering: pixelated`), keyboard, Gamepad API, touch, an `AudioWorklet` fed per
      frame, the battery RAM in OPFS
- [ ] `web/index.html`, `app.js`, `worker.js`: the player picks the dump (or a zip holding it), the worker
      identifies and converts it, offers every system of `platforms.json` as a download or plays it in the
      page; the ROM and the code stay in the browser's storage
- [ ] Pages workflow publishes the page with the templates

### M9 – Release v1.0

- [ ] Played through on every system; release notes with the known issues; tag `v1.0.0`

## Performance

The Game Boy Color is slow (8.4 MHz at double speed) and any modern machine runs it fast; the aim is to spend
as little as possible anyway, so phones stay cool, the browser is smooth and fast forward is fast. The
measures, roughly by their weight:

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
   per-bank sorted tables and a direct-mapped cache in front.
8. **The picture once a frame.** The PPU writes final `0x00RRGGBB` pixels through a palette cache (palettes
   change rarely); the platform uploads 92 KiB to one streaming texture; SDL's renderer scales on the GPU.
9. **No threads to hand over between.** The guest runs on the main thread and is paced inside its VBlank:
   no locks, no copies of the frame between threads.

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
| Interrupt latency: checks only at block ends | an interrupt a few instructions late | blocks are short; checks also after writes to IE, IF and after `ei`; timing-sensitive spots get finer checks by manifest hint |
| SDL3 brings C (and Java on Android) | the "Rust only" rule | our sources stay Rust; SDL3 is a dependency built by its crate, and its Java classes are compiled by CI from SDL's source (decision log) |
| `rustc` on lifted code | build times | shards per bank group, as TechnoMageRecomp (measured in M3); Cranelift for quick turns |
| JSPI in browsers | Safari | JSPI is in Chrome and Firefox; Safari not a target for v1.0 (as TechnoMageRecomp) |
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

## Decision log

| Date | Decision |
|------|----------|
| 2026-12-02 | The project follows TechnoMageRecomp: MIT license, the workspace and crate layout, the manifest, the converter with CLI and browser page, the shell templates, CI and packaging, the conventions (`CLAUDE.md`, `CONTRIBUTING.md`). Platforms as `platforms.json` there: Windows, Windows ARM64, Linux, Linux ARM64, macOS, Android, iOS, the browser. |
| 2026-12-02 | **SDL3 is the platform** (the maintainer's call), unlike TechnoMageRecomp's Bevy: a 160×144 picture needs no 3D API, and SDL3 brings window, renderer (Vulkan, Direct3D 12, Metal, OpenGL), gamepads with their mapping database, touch, audio streams and the mobile systems in one tested library. Called through `sdl3-sys` (the C API) behind `rc-platform`; nothing above it names SDL. Development links the system's SDL3; CI and the templates build it from source and link it statically (`sdl-static`), so packages carry nothing beside the program. |
| 2026-12-02 | **"Rust only" means our sources**: no C, C++, assembly or Java in the repository, and no C compiled for our code. SDL3 is the one C dependency, built by its crate; on Android its `SDLActivity` Java classes are compiled by CI from SDL's source into the template (SDL has no NativeActivity backend). |
| 2026-12-02 | **No SDL in the browser**: SDL3 on the web needs Emscripten, and the converter page makes the game's code as a WebAssembly module of its own at run time. As TechnoMageRecomp: the runtime builds for `wasm32-unknown-unknown` with plain imports from `web/player.js`, the guest is a JSPI coroutine that gives way at each frame. |
| 2026-12-02 | **No download**: Wario Land 3 is Nintendo's and sold today, not abandonware. The converter (CLI and page) takes the player's own dump, checked by SHA-256 against the manifest; nothing in the project fetches or ships it. |
| 2026-12-02 | **The interpreter first** (M1): an exact SM83 interpreter with the whole Color Game Boy runs the game before anything is lifted. It is the reference for difftests and frame comparisons, gives the run traces discovery needs, and stays as the fallback for code in RAM and for anything discovery missed. |
| 2026-12-02 | **Calls as host calls with a return check, every block enterable**: lifted `call` is a host call; `ret` pops into `pc` and returns; the caller continues only when `pc` is its continuation, else it returns too and the dispatcher enters the code at `pc`. Since every block start is an entry, the guest stack alone decides where execution goes (stack tricks work), and a long chain of jumps between functions can always be cut by returning to the dispatcher. |
| 2026-12-02 | **The guest on the main thread, paced in its VBlank**: the runtime calls `Host::frame` when the PPU enters VBlank; the platform shows the picture, reads input and waits there. No guest thread, no hand-over (TechnoMageRecomp needed one for Bevy's loop). |
| 2026-12-02 | **Cycles in machine cycles in lifted code, dots in the hardware**: lifted code adds constant machine cycles; the runtime converts with the speed in effect (4 dots, 2 in double speed). Speed changes only at `stop`, which always enters the runtime. |
