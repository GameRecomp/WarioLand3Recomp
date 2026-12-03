# Wario Land 3's saves

<img src="../tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

The 32 KiB battery RAM (MBC5, four banks of 8 KiB), as found by watching the game save and load and by
following where it copies from (2026-12-03). The editor `wl3save` (`games/warioland3-save`) reads and
writes all of it; its in-game test loads an edited save in the game and checks every value.

```sh
cargo run --release -p warioland3-save -- show WarioLand3.json --rom "orig/Wario Land 3 (World) (En,Ja).gbc"
cargo run --release -p warioland3-save -- set WarioLand3.json coins=999 treasures=all --in-place
cargo run --release -p warioland3-save -- convert emulator.sav WarioLand3.json   # and back: OUT.sav
cargo run --release -p warioland3-save -- help
```

The shell and the browser keep the save as `WarioLand3.json` ([below](#the-json-save)): the user directory
(docs/DEVELOPMENT.md) or the browser's storage. Without it they read `WarioLand3.sav`, the raw 32 KiB an
emulator or an older shell wrote, and save into the JSON from then on (the `.sav` is never written again).
The browser's "Save file" button exports the JSON and imports either (it replaces the browser's save and
starts the game again). The editor reads both and writes either.

## Records

Two kinds, each a copy of the WRAM the game keeps its state in, behind a four-letter magic:

| Kind | Magic | Contents (WRAM) | Length | Copies |
|---|---|---|---|---|
| progress | `war3` | 0xCA00–0xCA5A, bank 2's 0xD000–0xD010 | 112 | 0x0380, 0x0B80 |
| game in progress | `WAR3` | 0xCA00–0xCAC9, bank 2's 0xD000–0xD010, bank 1's 0xD000–0xD149 | 553 | 0x0000, 0x0800, 0x0400, 0x0C00 |

- The **progress** record is written at a new game and whenever the game saves on the map (back from a
  level); the title then continues on the map.
- The **game** record is written by "save" in the pause menu (the game then goes back to the title): the
  level, Wario and the objects as they are, with the level's map and objects in cartridge RAM banks 1–3
  (two areas: bank 1 with the first half of bank 2, bank 3 with the second half). Continuing it clears the
  magic of the copies at 0x0000 and 0x0800; the other two stay.
- At start the game looks at progress 0x0380, game 0x0000 and 0x0400, then the copies 0x0B80, 0x0800,
  0x0C00. A record whose sum is wrong is cleared (its magic zeroed); with no valid record the game fills
  the best times and golf results with 0xAA (none).

## Sums

Each record copy and each level area has a 16-bit sum of its bytes (high byte first), kept three times:
at 0x0790 + k, 0x07E0 + k and 0x0FA0 + k. The game takes the value two of the three agree on.

| k | Sum of |
|---|---|
| 1, 3 | progress at 0x0380, 0x0B80: the 108 bytes after the magic |
| 5, 7, 9, 11 | game at 0x0000, 0x0800, 0x0400, 0x0C00: the 0xCA + 0x11 bytes after the magic and the first **two** bytes of bank 1's part (the game's loop for the 330 bytes ends after its second step, on saving and on loading alike) |
| 13 | level area 1: cartridge RAM 0x2000–0x4FFF |
| 15 | level area 2: cartridge RAM 0x5000–0x7FFF |

The byte at 0x0790, 0x07E0 and 0x0FA0 (k = 0) says how far a save got (0x10, 0x11, … per step); 0 when it
finished. Anything else makes the game repair the records at start.

## The progress, byte by byte

WRAM addresses; in the progress record at 0x0384 + (address − 0xCA00) and 0x03DF + (address − 0xD000)
for bank 2, in the game record at 0x0004 + (address − 0xCA00), 0x00CE + … and 0x00DF + … for bank 1.

| Address | Holds |
|---|---|
| 0xCA00–0xCA03 | save counter, 32 bits, high byte first (one more each save) |
| 0xCA04–0xCA05 | coins, BCD: hundreds in 0xCA04's low digit, tens and ones in 0xCA05 (0–999) |
| 0xCA06 | the current stage: the level times 8 and a part (0xFF and 0xC8 special) |
| 0xCA07–0xCA38 | best times of the 25 levels, two BCD bytes each (minutes, seconds); 0xAA 0xAA: none. The game keeps the lower time |
| 0xCA39–0xCA3A | treasures found, BCD (hundreds, then tens and ones); the game counts them again from the bits |
| 0xCA3B | time of day: bit 4 night; bit 7 a switch due at the next return to the map (set on leaving a level; the map turns bit 4 over then); bit 0 the map's copy of the time |
| 0xCA3C | an event after one of nine special treasures (0x81–0x89), and flags (bit 6); open in detail |
| 0xCA3D | bit 1: the game beaten (the title offers the time attack); bit 0: open (checked with all 100 treasures) |
| 0xCA3E–0xCA41 | a bit a level (bit 0 of 0xCA3E: level 1): all eight musical coins found; the game checks all 25 together |
| 0xCA42–0xCA45 | golf: the best result of each of four courses (lower is better); 0xAA: none |
| 0xCA46 | language: 0 Japanese, 1 English (chosen on the title screen) |
| 0xCA47–0xCA5A | **(open)**: zero in every save so far |
| bank 2 0xD000–0xD00C | the treasures, a bit each: treasure n (1–100) is bit n mod 8 of byte n / 8; bit 0 of 0xD000 (treasure 0) is always set |
| bank 2 0xD00D, 0xD00E, 0xD010 | **(open)**: 0xFF, 0x1B (0 before the first level), 0 so far |
| bank 2 0xD00F | the level Wario is in or was last in, 1–25 |

Game record only: 0xCA5B (the current level's chests, bits 4–7: grey, red, green, blue opened),
0xCA5C–0xCAC9 (Wario, the camera, the level's state), bank 1's 0xD000–0xD149 (the objects and the rest).
The editor leaves them to raw edits; the JSON save names them (below).

The game also writes 25 bytes at 0x0FE0–0x0FF8, outside every record and sum (one a level? seen after
continuing a game in progress: 0x80 at levels 1 and 5, 0x02 at 16 and 24): **(open)**. The JSON save keeps
them in `open_0fe0`.

**Which treasure is where.** Each level has four chests, grey, red, green and blue, and the game lists
their treasures in a table of 25 × 4 numbers (the treasures are numbered 1–100 in another order than the
levels). The editor reads that table from the player's cartridge (`--rom`) and names the chests by
level and colour; without it, treasures go by number.

## The JSON save

`WarioLand3.json`, written by the shell and the browser (`wl3save::json`), read back into the battery RAM
when the game starts. Everything the game reads has a place in it, so the game cannot tell it from the
battery RAM it came from: the same memory after CONTINUE, the same next save (the in-game test checks
both). Each record is kept once, as the game takes it (its first valid copy), and written into the copies
it lists; the sums are made again on loading. Hand edits are checked: a wrong value stops the game with
its name rather than being saved over.

```json
{
  "format": "Wario Land 3 save",
  "version": 2,
  "progress": {
    "copies": ["A", "B"],
    "saves": 12,
    "coins": 123,
    "stage": 0,
    "best_times": [null, "2:34", null, ...],
    "treasure_count": 3,
    "night": true, "night_switch_due": false, "map_night": true,
    "event": 0,
    "game_beaten": false,
    "music_coins": [1],
    "golf": [null, 40, null, null],
    "english": true,
    "treasures": [5, 21, 50],
    "level": 1,
    "open_ca47": [0, 0, 0, ...],
    "open_d00d": 255, "open_d00e": 27, "open_d010": 0
  },
  "game": {
    "copies": ["C", "D"], ...,
    "in_level": {
      "chests_opened": ["red"],
      "wario": { "y": 752, "x": 56 },
      "camera": { "y": 616, "x": 0 },
      "objects": [
        {
          "in_use": true, "drawn": false, "hidden": false, "front": true, "flags_other": 0,
          "y": 720, "x": 187, "bank": 0, "oam_y": 120, "oam_x": 195,
          "frame": 2, "frame_table": 16507, "code": 16489,
          "open": { "01": [14, 204], "08": [2, 242, 0, 246, 6], "12": [210, 65, ...] }
        },
        null, ...
      ],
      "running": { ... },
      "open": { "CA5C": [0, 0, 112, 88, 88], "CA65": [...], "1:D120": [...] },
      "map": ["0a0a0b...", ...],
      "map_backup": [...]
    }
  },
  "open_0fe0": [128, 0, 0, 0, 128, ...],
  "extra": {
    "program": "warioland3 0.1.0",
    "written": "2026-12-03T11:36:45Z",
    "writes": 40,
    "play_seconds": 5321
  }
}
```

| Key | Holds |
|---|---|
| `progress` | the progress record (`war3`), null before the first save |
| `game` | the game in progress (`WAR3`), null without one; the same names, and `in_level` |
| `copies` | the copies that hold the record: A, B (progress); A–D (game; continuing clears A and B) |
| `saves` … `level` | the bytes of [the progress](#the-progress-byte-by-byte) by name; times as `"M:SS"`, none as null |
| `open_ca47`, `open_d00d`, `open_d00e`, `open_d010` | the progress bytes whose meaning is open (0xCA47–0xCA5A, bank 2's 0xD00D, 0xD00E, 0xD010), as numbers |
| `in_level` | the level of the game in progress: `chests_opened` (grey, red, green, blue); `wario` and `camera` (world pixels: 0xCA61–0xCA64, 0xCAC4–0xCAC7); `objects`, the eight slots of the object table (bank 1's 0xD000–0xD0FF, null where all zero) and `running`, the copy of the slot that ran last (0xD100–0xD11F), each by name as [docs/RESEARCH.md](RESEARCH.md) ("The object table") gives it, its open bytes in its own `open` by offset; `open`, the level's other bytes by address (the rest of 0xCA5C–0xCAC9, bank 1's 0xD120–0xD149); `map` (the level's map, level area 1: a row of 256 blocks a line, hexadecimal) and `map_backup` (level area 2, the copy a save from the pause menu leaves) |
| `raw` | values no name can hold (a digit where the game keeps none, a bit it never sets), by the game's address (`CA04`, `2:D000`, `1:D010`): hexadecimal from there on, written after the names. Empty in every save of the game so far |
| `open_0fe0` | 0x0FE0–0x0FF8, written by the game outside every record (open), when not all 0xFF |
| `other` | other bytes of the battery RAM outside the records, the sums and the level areas that are not 0xFF, by offset |
| `extra` | what the original cannot keep, never seen by the game: the program, when it wrote (UTC), how often, how long the game ran (the window: the time it was open; the browser: the frames run). Keys of your own stay as they are |

A file of another `version` is refused (version 1, with the level as hexadecimal, is not read).
