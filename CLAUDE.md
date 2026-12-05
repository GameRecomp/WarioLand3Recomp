# WarioLand3Recomp – orientation for a new working session

Static recompilation of Nintendo's *Wario Land 3* (Game Boy Color, 2000) into native code, on a Rust runtime
that replaces the Color Game Boy's hardware, with **SDL3** as the platform. Sixth project on the toolchain of
`../TechnoMageRecomp` (and `../TropicoRecomp`, `../CulturesRecomp`, `../HoMM4Recomp`, `../SackedRecomp`,
github.com/GameRecomp); TechnoMageRecomp is the template for the workspace, the converter, the web page and the
conventions. Start here, then read `docs/PLAN.md` (milestones, performance, decision log),
`docs/ARCHITECTURE.md`, `docs/RESEARCH.md` and `docs/TARGETS.md`.

## State (2026-12-05)

Version 1.0.0 (`VERSION`, release notes in `CHANGELOG.md`; the tag `v1.0.0` not yet set). M0, M3, M6b done; the rest far along (docs/PLAN.md). The interpreter with the whole CGB passes Blargg's
CPU and timing ROMs, `cgb-acid2` and 61 of mooneye's 67 CGB tests (`tools/test-roms`). The game's code is
lifted to Rust, native code (Cranelift, the converter's) and WebAssembly (the browser's); each gives the
interpreter's frames over the recorded session, and difftests hold every instruction form to it. The SDL3
shell has sound, gamepads, touch, saves, and the tiles as textures (packs, OmniScale smoothing at the screen's resolution, outline
font), widescreen and zoom-out around the unchanged picture (levels drawn from their map), and an
interpolation of the camera's and the objects' motion in fractions of a pixel (at 60 Hz half a frame late; untested on a faster display), and
the music played again by a SoundFont's instruments (M6d: `music = instruments`, notes read from the APU's register writes,
`rustysynth`, on by default with a built-in SoundFont cut out of GeneralUser GS, `assets/music/`; telling effects from music by the sound engine's state is open). `recomp convert` and the converter
page (`web/`, `rc-web`) make packages for every system of `platforms.json` (macOS and iOS on again 2026-12-05, untried on devices); the page plays in the browser with the window's settings, menu, view and tiles (tested in Firefox
with `tools/test-web.mjs`). Everything not original is a setting, improved by default (README, "The original, or improved"). A settings menu (F1), saves as JSON (`WarioLand3.json`; a raw `.sav` still read), a save editor (`wl3save`, docs/SAVES.md) and a CMake/VS Code
front end. Open: a playthrough by hand with traces (M4), device and CI runs (M7, M9). The
wider view is complete (objects drawn from the game's object table and made as far as the view reaches, part of the view: `rc_platform::WIDE_OBJECTS`).

```sh
cargo run -p rc-cli -- info "orig/WarioLand3.gbc"
cargo run --release -p rc-cli -- lift --trace traces/... "orig/WarioLand3.gbc"
cargo run --release -p warioland3         # SDL3 window, lifted code if lifted (--features sdl-static)
tools/audit.sh                            # what the pre-commit hook runs
```

## Facts that matter

- Input (git-ignored, in `orig/`): the player's dump `WarioLand3.gbc`, 2 MiB, SHA-256
  `b625ed03…aec77406`. MBC5 + 32 KiB battery RAM, 128 banks, CGB only. **Not abandonware**: nothing downloads or
  ships it; the converter takes the player's own file.
- Functions are keyed by (ROM bank, address). Bank 0 is `0x0000..0x4000`; banks 1–127 at `0x4000..0x8000`.
- Lifted `call` is a host call with a return check; every block start is enterable; the interpreter is the
  reference and the fallback (decision log).
- The guest runs on the main thread and is paced inside VBlank (`rc_platform::Host::frame`); the browser
  runs one frame per call, lifted code unwinding to the dispatcher (no JSPI).
- Every back end (lifted Rust, Cranelift's native code, the WebAssembly module) is held to the interpreter:
  difftests of every instruction form and frame hashes of whole runs (a recorded session, the attract demo).

## Conventions (same as the sister projects)

- **Rust only** for our sources: no C/C++/assembly/Java; SDL3 is the one C dependency, built by `sdl3-sys`.
  `tools/audit.sh` refuses such sources and every cartridge, save or archive file.
- Recompiler, runtime and hardware stay general; game-specific behaviour goes into `games/warioland3/`.
- Never commit, upload or paste the ROM, generated code, traces, disassembly or decompiled code. Addresses and
  behaviour described in our own words are fine.
- Every source file starts with `SPDX-License-Identifier: MIT`; no absolute home paths.
- Docs, code and comments in English (the maintainer writes in German).
- Commits in logical steps; author **and** committer `TerminShock <357108427+TerminShock@users.noreply.github.com>`
  (as in the initial commit). Never the local git identity. Messages describe the change only: no AI tools, models
  or attribution trailers (`tools/hooks/commit-msg` enforces it).
- No personal data anywhere in the repository.
- Keep the docs current: tick `docs/PLAN.md`, findings to `docs/RESEARCH.md` (unknowns **(open)**), decisions to
  the decision log, new dumps to `docs/TARGETS.md` and the manifest first.
