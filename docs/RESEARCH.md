# Research

Findings about the game and the hardware, in our own words, with addresses where they help. Unknowns are marked
**(open)**. No disassembly, no listings, no game text.

## The cartridge

Measured from the dump with `recomp info` ([TARGETS.md](TARGETS.md)): 2 MiB, 128 ROM banks; MBC5 with 32 KiB
of battery RAM in four banks; CGB only; entry at `0x0100` is `nop; jp 0150`; header and global checksums
correct. MBC5 has a ninth bank bit (`0x3000`), which a 128-bank cartridge leaves at 0.

## Open questions (docs/PLAN.md)

1. **Banking (answered in part).** The game switches the ROM bank by writing `0x2100` (once `0x2000` at
   `00:3f59`, once `0x3100`, the ninth bit, at start-up), always from bank-0 code: in a trace through the
   intro and the first level, no banked code wrote the MBC. The bank in use is kept at `0xC5FF`. Its
   trampolines take the bank from a register or a variable (`00:3a22`: B; `00:0dbe`, `00:0ac9`: `0xC0AC`),
   save `0xC5FF`, switch, call, and restore: so code at `0x4000..0x8000` always runs in the bank it was
   entered with, and which bank a trampoline enters is often known only at run time. Not every routine
   restores: `00:3f4e` maps bank `0x0C` (the sound engine's) and keeps the old bank in `0xD001`; the stubs at
   `00:3f00..3f4b` call it (or `00:3f62`/`00:3f75`, which may instead return past their caller) and jump
   into bank `0x0C`. The discovery summarises every bank-0 routine by the bank it leaves mapped.
2. **Jump tables (answered in part).** `rst $28` (`00:0028`) is a jump table dispatcher: A is the index, the
   table of 16-bit addresses follows the `rst` inline; it pops the return address as the table's address
   and jumps with `jp hl`. The targets then return to the caller of the function that used `rst $28`. In
   the trace, `jp hl` runs at only three places, and no return goes anywhere but to its call (once frames
   the code popped itself are dropped). **(open)**: where each table ends.
3. **Code in RAM (answered in part).** A routine at `0xFF80` in HRAM is called from some 580 places, another at
   `0xFFE8`; code also runs at `0xC200`, `0xC210` and `0xC800` in WRAM (353 RAM instructions executed in the
   first trace). **(open)**: what each does, and whether a native stand-in pays off.
4. **Hardware use (open).** Mid-scanline effects (palette, scroll or LCDC writes in mode 3), HBlank HDMA,
   double speed, the infrared port (`RP`, `0xFF56`), the joypad interrupt, `stop`. How does the game keep its
   day and night cycle without a clock (MBC5 has none)?
5. **Other dumps (open).** Do re-releases carry the same ROM?
6. **Save states (open).** Is there a point each frame where the host stack is empty (the dispatcher's loop),
   so that the whole state lies in `Cpu`, guest memory and the hardware?

## The game on the interpreter

- 2026-12-02: boots, shows the copyright screen and runs its intro (Wario in the forest) interpreted, with
  sound, in the SDL3 window and headless. Headless and unpaced the interpreter runs some 6 000 frames a
  second in a development build here: the game waits in `halt` most of each frame and the runtime skips to
  the next event.

- The title screen takes A (not Start); the language is chosen there. In the temple, Left opens the map
  and B returns; the map's first level is "Out of the Woods".
- A trace through the intro, the temple, the map and the start of the first level (12 600 frames) executed
  18 719 distinct instructions and found 501 function entries.

- `recomp discover` with that trace: about 109 KB of code in 24 of the 128 banks (35 KB of it executed by
  the trace), 2 469 entries, 123 inline tables, no dynamic sites, no problems; every instruction the trace
  ran is in the map.
- With a second trace further into the first level (jumping, enemies, the key, a music coin; 18 400
  frames): 126 KB of code (48 KB executed), 2 664 entries, 126 tables, no dynamic sites, no problems. Two
  tables had been read too far into code the new trace reached; the discovery now ends a table where code
  turns out to start and makes the map again.

## Hardware accuracy

| Test ROM | Result |
|----------|--------|
| Blargg `cpu_instrs`, `instr_timing`, `mem_timing`, `halt_bug` | pass |
| `cgb-acid2` | pass, identical to the reference image pixel for pixel |
| Blargg `cgb_sound` | 8 of 12: **(open)** 03 (trigger), 05 (sweep details), 09 (wave RAM read while playing), 12 (wave RAM write while playing) |

## Measurements

Performance numbers (frames a second, headless and unpaced) go here from M1 on, per change and machine.
