# WarioLand3Recomp

**Play *Wario Land 3* (Game Boy Color) natively on Windows, Linux (x86-64 and ARM64), macOS, Android and iOS,
or right in your browser, from your own cartridge dump.**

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
the same pictures as the runtime's own interpreter, frame for frame, through the intro and the first level so
far. The SDL3 window has sound, gamepads, touch, saving, colour correction, and the tiles as textures (packs,
smoothing, outline fonts). The converter makes packages for every system from your dump; the browser page
plays it in the browser. Not yet played through, and the packages for Windows, macOS, Android and iOS and the
page in a real browser are untested so far. See [docs/PLAN.md](docs/PLAN.md).

## Playing (once it is ready)

1. Download the converter for your system from the releases, or open the converter page.
2. `recomp convert "Wario Land 3 (World) (En,Ja).gbc" --system linux` (or `windows`, `macos`, `android`,
   `ios`, `linux-arm64`, `windows-arm64`) writes the game ready to run.
3. Or choose "Browser" on the page: the game is converted and stored in your browser and runs there.

## For developers

How it works and how to build it: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Rules: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE) applies to the code in this repository. The game is the property of its rights holders.
