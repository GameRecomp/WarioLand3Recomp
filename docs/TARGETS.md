# Targets

<img src="../tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

The cartridge images the project runs, pinned by hash in `games/warioland3/game.toml`. Only these are accepted:
the recompiler's seeds and hints are addresses in exactly this code.

## Wario Land 3 (World) (En,Ja)

One cartridge was sold in every region; it carries English and Japanese text.

| Field | Value |
|-------|-------|
| No-Intro name | `Wario Land 3 (World) (En,Ja)` |
| Size | 2 097 152 bytes (2 MiB, 128 banks of 16 KiB) |
| SHA-256 | `b625ed03e7553cc29ebc4203d919838312fc9f9f85915f5d2eddfe14aec77406` |
| SHA-1 | `bb7877309834441fd03adb7fa65738e5d5b2d7ba` |
| CRC32 | `480d0259` |
| Header title | `WARIOLAND3` |
| Manufacturer code | `AW8A` |
| CGB flag | `0xC0`: Color Game Boy only |
| Licensee | new code `01` (Nintendo) |
| Cartridge type | `0x1B`: MBC5 + RAM + battery |
| RAM | 32 KiB (4 banks of 8 KiB), battery-backed |
| Destination | `0x01`: overseas |
| Version | 0 |
| Entry | `nop; jp 0150` |
| Header checksum | `0x89` (correct) |
| Global checksum | `0x7633` (correct) |

`recomp info <file>` prints these facts for any dump and says whether it is this one.

## Not (yet) supported

Other dumps (for example from the Nintendo Switch Online or 3DS Virtual Console releases) are added only after
they are measured: by hash here and in the manifest first ([RESEARCH.md](RESEARCH.md), question 5).
