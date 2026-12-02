# WarioLand3Recomp – orientation for a new working session

Static recompilation of Nintendo's *Wario Land 3* (Game Boy Color, 2000) into native code, on a Rust runtime
that replaces the Color Game Boy's hardware, with **SDL3** as the platform. Sixth project on the toolchain of
`../TechnoMageRecomp` (and `../TropicoRecomp`, `../CulturesRecomp`, `../HoMM4Recomp`, `../SackedRecomp`,
github.com/GameRecomp); TechnoMageRecomp is the template for the workspace, the converter, the web page and the
conventions. Start here, then read `docs/PLAN.md` (milestones, performance, decision log),
`docs/ARCHITECTURE.md`, `docs/RESEARCH.md` and `docs/TARGETS.md`.

## State (2026-12-02)

M0 done, M1 nearly: the interpreter with the whole CGB plays into the first level (scripted input),
saves, gives identical frame hashes run after run; Blargg's CPU and timing ROMs and `cgb-acid2` pass
(`tools/test-roms`). `RC_TRACE=code` writes run traces to `traces/`. M2 in progress: `recomp discover`
builds the code map from traces and bank summaries (no problems, no dynamic sites with the first trace);
what remains is traces of a whole playthrough. M3 done: `recomp lift` writes Rust into `generated/`, the
shell includes it, and the lifted program gives the same frame hashes as the interpreter; difftests in
`runtime/difftest`. Next: M4 (a playthrough), M5 (performance). The maintainer
also wants the tiles as textures (M6b: packs, scaler, outline font).

```sh
cargo run -p rc-cli -- info "orig/Wario Land 3 (World) (En,Ja).gbc"
cargo run --release -p rc-cli -- lift --trace traces/... "orig/Wario Land 3 (World) (En,Ja).gbc"
cargo run --release -p warioland3         # SDL3 window, lifted code if lifted (--features sdl-static)
tools/audit.sh                            # what the pre-commit hook runs
```

## Facts that matter

- Input (git-ignored, in `orig/`): the player's dump `Wario Land 3 (World) (En,Ja).gbc`, 2 MiB, SHA-256
  `b625ed03…aec77406`. MBC5 + 32 KiB battery RAM, 128 banks, CGB only. **Not abandonware**: nothing downloads or
  ships it; the converter takes the player's own file.
- Functions are keyed by (ROM bank, address). Bank 0 is `0x0000..0x4000`; banks 1–127 at `0x4000..0x8000`.
- Lifted `call` is a host call with a return check; every block start is enterable; the interpreter is the
  reference and the fallback (decision log).
- The guest runs on the main thread and is paced inside VBlank (`rc_platform::Host::frame`); the browser
  suspends there with JSPI.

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
