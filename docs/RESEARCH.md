# Research

Findings about the game and the hardware, in our own words, with addresses where they help. Unknowns are marked
**(open)**. No disassembly, no listings, no game text.

## The cartridge

Measured from the dump with `recomp info` ([TARGETS.md](TARGETS.md)): 2 MiB, 128 ROM banks; MBC5 with 32 KiB
of battery RAM in four banks; CGB only; entry at `0x0100` is `nop; jp 0150`; header and global checksums
correct. MBC5 has a ninth bank bit (`0x3000`), which a 128-bank cartridge leaves at 0.

## Open questions (docs/PLAN.md)

1. **Banking (open).** Where does the game keep its current bank (a shadow variable in HRAM or WRAM), how does
   it switch (writes to `0x2000` or `0x2100`), and what does its far-call routine take (bank and address in
   which registers, inline after the call)?
2. **Jump tables (open).** Which `rst` vectors dispatch through tables, and where are calls followed by inline
   data?
3. **Code in RAM (open).** The OAM DMA routine in HRAM is expected; anything else copied to WRAM and run there?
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

## Hardware accuracy

| Test ROM | Result |
|----------|--------|
| Blargg `cpu_instrs`, `instr_timing`, `mem_timing`, `halt_bug` | pass |
| `cgb-acid2` | pass, identical to the reference image pixel for pixel |
| Blargg `cgb_sound` | 8 of 12: **(open)** 03 (trigger), 05 (sweep details), 09 (wave RAM read while playing), 12 (wave RAM write while playing) |

## Measurements

Performance numbers (frames a second, headless and unpaced) go here from M1 on, per change and machine.
