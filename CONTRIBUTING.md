# Contributing

<img src="tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

Thanks for helping. Please read this first. Rule 1 protects the project.

## Setup

```sh
git config core.hooksPath tools/hooks    # once per clone: audit before each commit, commit message check
```

## Rules

1. **No copyrighted material, anywhere.** That covers files, commit messages, issues, PRs and CI artifacts. It
   includes the ROM, anything from `orig/`, `generated/` or `traces/`, disassembly or decompiled listings of the
   game, screenshots, graphics, music or text from the game, and code from projects whose license does not
   allow it. Describing *behaviour* in your own words (for example "the routine at `00:0a3c` switches the ROM
   bank and calls the address in HL") is fine and encouraged.
2. **No personal data or absolute machine paths** in committed files. Use paths relative to the repository root.
3. **Rust only.** No C, C++, assembly or Java sources. SDL3 is the one C library, built by its crate; other
   crates that wrap C libraries need a decision in the log of [docs/PLAN.md](docs/PLAN.md) first.
   `tools/audit.sh` refuses such sources.
4. **Every source file starts with an SPDX identifier** within its first five lines:
   `SPDX-License-Identifier: MIT`. `tools/audit.sh` enforces this.
5. **Hashes, not files.** New dumps are added by hash and size ([docs/TARGETS.md](docs/TARGETS.md) and the
   manifest).
6. **Keep it deterministic.** The recompiler output must not depend on the host, the time or the order of hash
   maps. The runtime must give the same frames from the same input.
7. **Keep shared code general.** Game-specific behaviour goes into `games/warioland3/` and its manifest, never
   into a special case in the recompiler, the runtime or the hardware.
8. **Tests go with the change.** The lifter gets difftests against the interpreter, the hardware gets unit tests
   and test ROM runs, the manifest is covered by the consistency test.

## Style

- Rust: stable toolchain, `cargo fmt`, `cargo clippy --all-targets -- -D warnings`. `unsafe` only in `rc-abi`
  and `rc-runtime` (memory map, executable memory), the platform layer (SDL), the shells
  (`games/warioland3`: Android's entry, iOS's code section; `warioland3-web`) and `rc-web` (plain exports),
  each block with a `// SAFETY:` comment; every other crate forbids it.
- Docs: English, short sentences, facts with sources. Open questions are marked **(open)** in
  [docs/RESEARCH.md](docs/RESEARCH.md).

## Commits and PRs

- Commit messages describe the change only. They do not mention AI tools, models, vendors or sessions, and they
  carry no attribution trailers for them. `tools/hooks/commit-msg` enforces this.
- One topic per PR. Reference the milestone (for example `M1: the PPU's STAT interrupt`).
- Update the status in [docs/PLAN.md](docs/PLAN.md) when a checklist item is done.
