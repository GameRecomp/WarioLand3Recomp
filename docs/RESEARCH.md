# Research

<img src="../tools/icons/warioland3.svg" width="64" height="64" alt="" align="right">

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
   first trace). Measured 2026-12-03 over the first level: 182 interpreted instructions a frame, 40 % of
   them the countdown at 0xFFEC (`dec a; jr nz` in the OAM DMA routine, now skipped whole), 0xFF80 a
   routine of ten instructions called about 6 times a frame, the rest at 0xC200; all under 3 % of a
   frame's time, so no native stand-ins.
4. **Hardware use (open).** Mid-scanline effects (palette, scroll or LCDC writes in mode 3), HBlank HDMA,
   double speed, the infrared port (`RP`, `0xFF56`), the joypad interrupt, `stop`. How does the game keep its
   day and night cycle without a clock (MBC5 has none)?
5. **Other dumps (open).** Do re-releases carry the same ROM?
6. **Save states (open).** Is there a point each frame where the host stack is empty (the dispatcher's loop),
   so that the whole state lies in `Cpu`, guest memory and the hardware?
7. **Wider views (docs/PLAN.md M6c).** Found in the first level (2026-12-03, by matching the screen's tiles
   against memory; no code read):
   - The **BG map is a ring** the game fills just ahead of the camera: two or three tile columns past the
     screen's edge in the direction of scrolling, so the other columns of the 32 still hold what lay
     behind (about nine). Enough for a little on one side, not for 16:9 (six columns each side).
   - The **level's block map** is in cartridge RAM: one byte per 16 × 16 block, 256 blocks a row, the rows
     from SRAM 0x2000 (banks 1–3) on, so up to 4096 × 1536 pixels; the whole level, not a window of it.
   - **Block to tiles**: four tile numbers per block at WRAM 0xC600 (bank 0, 256 × 4 bytes), the four CGB
     attributes at 0xD300 of WRAM bank 3; the ROM holds the tile sets' copies the game loads there. The
     tiles themselves are all in VRAM while the level runs.
   - The **camera** is not kept as a plain 16-bit pixel position (no such value moved with it); the world
     position follows from SCX/SCY and the block map instead: of the few multiples of 256 it can be, the
     one whose blocks give the tiles on screen.
   - Levels have no HUD on screen (the window is off, WY = 144).
   - **Frame textures** (2026-12-03): the map's frame is the orange check 4c8c2d0623b790d5, flipped
     both ways every other row; the tiles at the map picture's edge (63ee98...) carry its dark border.
     The attract demo's lesson sits in green checks of two tiles (d519a355..., 8463251c...)
     alternating by row and column; its edge tiles differ left and right. The pause menu's red and
     green checks are one tile (83f0d668e6d7fcd3) in palettes 1 and 2 alternating by row and column,
     the screen's outer columns (2026-12-04). (Shapes as `TileKey::shape_hash`.)
     The map's bar (Select: next map, the treasures, the help, the coins) scrolls the map down
     (SCY 236): of the orange frame only the name box's sides show, one row of the texture's two
     (2026-12-05); the rows below it in the BG map hold the other. The treasures' screen (the bar's
     first icon) has no frame texture: a band at the top (a zigzag row repeating every 4 cells, two
     plain rows with the count, another zigzag) and a zigzag row at the bottom, the scroll of chests
     between them on black; the map beside the screen is tile 0 throughout.
     The time attack's best times (START on the map once the game is beaten) lie on two blues
     in checks: one tile in palettes 1 and 3 alternating by row and column (ae5c0427abc31345),
     only in the map's rows below the list (30–31, ten cells side by side), which the list's
     scrolling then writes over. The map's pictures use the same check tile, two at a time.
   - **The map's level names** (2026-12-03) are not set from a font: each is a picture of 2 rows of 16
     tiles (0x200 bytes) in bank 37 from 0x4000 (26 English names and empty blocks), copied into VRAM as
     the cursor moves. Their letters are proportional, 4–5 pixels wide and 10 high with descenders, often
     touching ("Th", "of"). The Japanese names (2026-12-04) are pictures of the same kind in bank 36 from
     0x4000 (the same places: the temple, then the levels by area), their characters on a fixed pitch
     of 8 pixels, 12 high, kana and kanji alike (89 shapes of 86 characters), some curves softened
     with a few pixels of colour 2. Read with `lines.txt`'s cells: each matched against a CJK font's
     renderings and the name's meaning.
   - **Rooms and doors** (2026-12-04): a level's map is cut into 256-pixel sectors; the room shown
     (WRAM 0xC0A0) is Wario's sector, row × 10 + column (0 at the level's start), worked out from his
     place (0xCA61–0xCA64) when a door is gone through. The stage (0xCA06: the level from 0 times 8 and
     a part, bit 2 night) picks a table of 30 rooms (bank 0x30's pointers at 0x4319, the rooms in bank
     0x30 below stage 100, else 0x31), 8 bytes a room: an id, the camera's bands (top and bottom, left
     and right, a nibble each), their flags (0xC0BA), the object set (0xC0C8: bank 0x19's table at
     0x5009, 4 bytes a set: the common kinds, and a list of the room's own kinds at its second word plus
     9), the area's graphics and palette. The level's steps (bank 2's table at 0x4004): 1 the start, 2
     fading in, 3 playing, 4 fading out for a door, 6 the room loaded (Wario put at its door), 7
     fading in, back to 3; the start takes the room from 0xCA5D instead of 0 when 0xCEEF & 0x3C (a
     game continued). Sent to step 4 with Wario's place in another sector while the level fades in
     at its start, the game goes there as through a door; from step 3 the room stays empty.
     A room's first byte is the sector its door leads to (BCD); Wario comes out at the matching door
     there, which may be a pipe (the game's rise out of it is not part of the door steps: Wario is
     stuck in it) or far from a fight in a tall room. **Bosses**: rooms whose own kinds are large
     objects (their first byte 0x40–0x5F); a slot holding such a kind marks the boss as made. Surer:
     the song playing (WRAM bank 3, 0xD01B; a level's own, 0x27 in every boss fight once it starts,
     2026-12-05). Ten found and entered (`rc_platform::BOSSES`, with where Wario is put): N1, N4,
     N6, W1, W2, W3, W4, S1 and two in E1: the ghost behind room 23, and the one in the swamp
     behind room 14, whose door leaves Wario beside a turtle: ridden to the right it stops under a
     wooden lattice, and climbing it starts the fight (the creature rises from the water). Found by
     scanning every room of every level (by day, by night, with no and with all treasures) for the
     boss song, Wario set across each sector. The last fight is stage 0xC8 (one room, object set
     0xF0), which the map sets (with 0xFF for the golf) and the level mode then plays.
   - **The game's modes** (2026-12-04): WRAM 0xC09B picks the running mode (bank 1's table at 0x4004,
     most entries a far call into their bank), 0xC09C its step. Seen: 0 the title, 0x0E the start's
     menus, 1 the map and the story, 2 a level, 4 a talk; set by hand from a level: 3 a level's end
     (CLEAR), 5 the golf hut (one play 10 coins), 9 a treasure chest, 0x0A the mini-golf's choice of
     courses (a course 50 coins; B leaves it), 0x0C game over. The map's step is 8 and above once it
     shows. The level names' pictures carry their codes (N1 … E7), so they are found by reading them
     (all 25 read with the outline font's table).
   - **The scene state** (2026-12-03): WRAM 0xC09C counts the steps of the running scene (0–3 as one
     begins, the title 4–7, the language menu 17–18, the map 8–11 and 24–33); it is 19 exactly while the
     story after "New Game" plays, from the forest to the end of the temple's talk (frames 2461–8932 of
     the recorded session), and never in 30 000 frames of the attract demo. **(open)**: whether other
     story scenes (the ending, the treasures) use 19 too.
   - The **camera** (2026-12-03): the screen's world position is at WRAM 0xCAC4–0xCAC7 (y, then x, high
     byte first; the same as the place found from the block map). Its bounds for the room are set when
     the room is entered: 0xC0B7 and 0xC0B6 the top band and one past the bottom band of 256 pixels,
     0xC0B8 and 0xC0B9 the left and one past the right, 0xC0BA flags (bit 4: the right bound 0x40 into its
     band instead of 0x60; bit 5: the left 0x20; bit 6: the top 0x20; bit 7: the bottom 0x48 instead of
     0x68). The first level's first room: x 0–320, y 512–616.
   - **Objects and the camera** (2026-12-03): a routine in bank 0x18, called for every object, tests it
     against two windows around the screen: 24 pixels beyond each edge (shown) and one where it is
     kept (111 pixels left, right and below, 92 above; farther away it is removed). Widening the first for a wider view would not show the objects: OAM's x is 8
     bits (an object 40 pixels left of the screen reads like one 40 pixels right of it), and the view
     leaves out objects wholly off screen because games park unused ones there. It would take drawing
     them from the game's object table instead (decision log).
   - **Ten objects a line** (2026-12-04): in the 25 level runs of `tests/levels.rs` (3001 frames each)
     about 100 frames have a line with more than ten objects; the hardware drops the rest, and Wario or
     an enemy is see-through for that frame (as on the console). `sprite_limit = false` draws them all;
     mode 3 is timed for the first ten still, so the game sees no difference.
   - **Objects gone with smoothed tiles** (2026-12-04): with `tiles = smooth` an object's tiles are
     smoothed with what is around them, so a moving object needs new textures most frames; only so
     many are smoothed a frame (2 ms; about 26 at factor 8 while 183 were wanted in the first level),
     and the rest were left out of the frame, the background's quads covering the object: Wario or an
     enemy gone for a frame or more, the limit off or not. They are drawn plain now until smoothed.
     Smoothing took the background's textures first, so while the background brought many new ones
     (Wario climbing a ladder: the view scrolling up, a wider view a wide row a few frames) Wario
     stayed plain for long; the objects' textures are smoothed first now (few, and the same again).
   - **Wario's place** (2026-12-04): his place in the world is WRAM 0xCA61 (y) and 0xCA63 (x), words
     high byte first (found by searching WRAM for a word that follows his sprites plus the camera; it
     holds in 98.5 % of the frames to the pixel, the rest a pixel or two of bobbing). His 6–8 OAM
     entries (palette 0, bank 0) are written in an order that changes with his animation frame, and an
     effect (dust) put before them moves them all one index on.
   - **Wario's state** (2026-12-05, bytes that keep one value through the first level's ordinary frames
     and another through a burning and a sting, in a session; the rumble reads them): 0xCA94 his form
     (0 himself, 1 stung: blue with sparks, about two seconds; 2 burning: some thirteen seconds), 0xCA8E
     flags with it (0xC1 burning, 0x85 stung); 0xC1A1 and 0xCA7B 4 normally, 9 while transformed or
     rolling; 0xC04D–0xC04F a copy of his colours, 0xFF/0xFF/0x7F on the frames a shock (a charge into a
     spear) flashes him white, every 8 frames for about a second. **(open)**: the other forms' numbers.
   - **A slot's first frame** (2026-12-04): a slot just taken can hold the screen place (0x0D/0x0E) and
     frame of the object before it for one frame (seen with thrown objects, flags 0xC1, then 0xCB); the
     game does not draw it then (bit 1 clear) and its code puts both right in the next frame. Objects
     made at a block start with bit 4 set (not drawn) for two frames. The wider view leaves out a slot
     taken since the frame before unless the game draws it (an enemy showed another's tiles for a frame).
     In the 25 level runs an object beyond the window has its place within 8 pixels of its world
     position less the camera's (it lags when moving); only such first frames lie further off (up to
     128). So the wider view also leaves out an object beyond the window whose place lies more than 16
     pixels off: a slot taken over with no frame free between, by an object that looks the same to the
     first test (still seen now and then in play, 2026-12-04).
   - **The object table** (2026-12-03): eight slots of 32 bytes at WRAM 0xD000 (bank 1); a slot is
     copied to 0xD100 while it runs. Byte 0 the flags (bit 0 in use, bit 1 drawn: set by the window
     test above and cleared for hidden objects too, bit 4 not drawn, bit 7 drawn in front), bytes
     3–4 the world y and 5–6 the world x (low byte first), byte 7's high nibble the bank of its
     frames (0x60 plus it), 0x0D and 0x0E its place on the screen as OAM holds it (y + 16 and x + 8
     less SCY and SCX, 8 bits), 0x0F the frame, 0x10–0x11 its frame table (a word per frame), 0x1E–
     0x1F its code (in bank 0x10 plus byte 7's high nibble). A frame is a list of four bytes (y and
     x signed from the object's place, tile, attributes) ended by 0x80. A routine in bank 0 (0x3000)
     copies a frame into the OAM buffer at 0xCC00, for the slots with bits 0 and 1 and not 4, those
     with bit 7 first. The picture shows the table as it was a frame before (OAM is copied from the
     buffer in the next VBlank). Objects beyond the window still run and animate.
   - **Objects are made from the level's map** (2026-12-03): a block byte with bit 7 holds an object
     not made yet; its kind (1–15) is a nibble at 0xB0 + x / 2 of the same 256-byte map row (high
     nibble for even x; so levels are at most 160 blocks wide), and the room's kinds are a table of
     pointers at bank 1's 0xD120 (loaded per room, bank 0x19 0x4000) to eight bytes each in bank 0x19.
     As the BG ring takes in a column (or a row), bank 3 (0x5132, 0x519E) looks at its 12 (13)
     blocks and calls bank 0x19's 0x40E5 for the marked ones: a free slot gets the block's address
     (bytes 1–2: x, then 0xA0 + row), the world position (the block's bottom middle: x = 16 bx + 8,
     y = 16 by + 16), the kind's bytes (7–9, the frame table 0x10–0x11, the code 0x1E–0x1F, the
     flags: the kind's last byte with bits 0 and 4), 0x7F at 0x14, 0x21 at 0x1A, 0x82 at 0x1C; bit 7
     of the block is cleared. When the game removes an object it sets bit 7 again, so it is made
     anew the next time its column comes into reach. Bit 7 is no part of the block: its tiles are
     those of the block number without it (2026-12-04: the wider view looked the cells up with it and
     drew another block, a box where an enemy, a ghost, was still to be made or had been removed;
     `tests/levels.rs` now holds every cell under the screen from the map to the background's). Nothing is made while 0xCED4 is set. So
     objects appear about 24 pixels beyond the screen; a wider view saw those ahead only from there
     (a wider view makes them as far as it reaches, `WIDE_OBJECTS`, decision log).
   - The **attract demo** shows no level with a map: its scenes play small inside a framed screen (with a
     row of boxes below), so the view gets bars there; the wider view's tests need a run that plays a
     level (`tools/first-level-input`).
   - **Every level** uses this layout (2026-12-03, `tests/levels.rs`: all 25 entered and walked). The map
     is level area 1 alone, cartridge RAM 0x2000–0x4FFF (48 rows of 256 blocks); 0x5000–0x7FFF holds the
     backup copy a save from the pause menu makes, which must not be searched (it fits the screen too).
   - **(open)**: the map screen, the temple, bonus games; the objects' table; what changes the block map
     while playing (broken blocks).

8. **Saves (docs/SAVES.md).** The battery RAM's records, copies and sums, and the progress byte by byte
   (2026-12-03). **(open)**: 0xCA47–0xCA5A, bank 2's 0xD00D, 0xD00E, 0xD010, bit 0 of 0xCA3D and the
   flags of 0xCA3C (zero or constant in every save so far; a save from later in the game would show them);
   25 bytes at 0x0FE0 outside every record, written by the time a game in progress is continued.

9. **The sound engine (docs/PLAN.md M6d).** It runs from bank 0x0C (entered through `00:3f4e`, the old bank
   kept in `0xD001`). **(open)**: where it keeps the song playing, each channel's note (before it becomes a
   frequency), instrument, volume and pace, whether a sound effect holds a channel, and the tempo: to be
   found as Wario's place was, by searching WRAM for values that follow the APU's register writes (a note's
   frequency, a trigger) over a session; and which songs use the wave channel for samples (Wario's voice).

   Found 2026-12-05 (the register writes from the APU's tap, `RC_MUSIC_LOG=raw`, against WRAM each frame over
   `tools/first-level-input`'s session; never committed):
   - **How it writes a note.** Each note is three steps within a millisecond: a silent trigger (NRx2 `0x08`:
     volume 0, rising, no pace; then NRx4 `0x80`), the duty, NR51 and the frequency without a trigger, then the
     envelope and a trigger with the frequency's high bits. Some notes are struck again a few frames later with
     only the envelope new (a lower volume, no frequency written): the engine's own decay. The decoder treats
     the first as an end and the second as the same note growing louder (docs/PLAN.md M6d).
   - **Its channels' blocks** lie in WRAM bank 3 (the game leaves SVBK at 7 at the frame's end, so they are not
     at 0xD000.. then): 0x18 bytes each from 3:D220 (channel 1), 3:D238, 3:D250, 3:D268 (the noise). The first
     byte changes with nine in ten of a channel's triggers and never otherwise; it reads 0x00 or 0xA0. Bytes 4–5
     hold a pointer into bank 3 (0xD0xx–0xD1xx), byte 7 counts down a frame at a time (a note's length?).
   - **No frequency in WRAM.** No word of any of the eight banks equals a channel's 11-bit frequency (either
     byte order) in most frames: the engine keeps notes, and makes frequencies only as it writes them.
   - **The jump's sound** writes NR10 `0x15` (the first square's sweep, so the decoder leaves it to the chip)
     and slides the second square down by a few steps a frame; when it starts, the blocks of channels 1, 2 and
     4 change together, channel 1's to other contents (its pointer 3:D040), and 0xCA77 (perhaps Wario's own state) and 3:D040–D041
     change from 0. **(open)**: which byte says that an effect holds a channel (the hook `Surroundings::music_held`
     waits for it), where the song's number and tempo are, and what the 0xA0 means.
   - **Sound effects by number** (2026-12-05, the stubs' calls logged over a session with charges, jumps
     and ground pounds; the frames around each looked at, nothing kept): the game asks for an effect with its
     number in BC through `00:3f0c`, which calls `3f62` and goes on in bank 0x0C at 0x41B8; `3f62` holds a lock (bit 7 of 0xD000: busy,
     then it returns past its caller), pushes AF and calls `3f4e`, which maps bank 0x0C (written to
     0x2000 with `0x3f6f`, AF and `0x3f0f` on the stack). Seen in the first level: 0x0101 a jump, 0x0104
     a step, 0x0103 a charge starts (not always), 0x0105 a block smashed, 0x0107 the charge's steps (two
     frames after B, again every 7 frames while it runs), 0x0109 a coin, 0x010a/0x010b rolling, 0x010c crouching, 0x0112 perhaps a
     door, 0x0113 a charge into a spear, 0x0114 a jump onto an enemy, 0x0117 an attack (charge, roll)
     hitting an enemy, 0x0118/0x011e/0x011f/0x0122/0x0173 Wario on fire, 0x011a Wario hurt, 0x0131 a
     music coin, 0x0140/0x0141 a spider's sting and its end, 0x014a a ground pound landing, 0x0000 the
     effect stopped. `3f48` starts a song (number in BC), `3f18` stops one. **(open)**: the effects of
     bosses, keys, treasure chests and the other transformations (the rumble's table grows with them).

## The game on the interpreter

- 2026-12-02: boots, shows the copyright screen and runs its intro (Wario in the forest) interpreted, with
  sound, in the SDL3 window and headless. Headless and unpaced the interpreter runs some 6 000 frames a
  second in a development build here: the game waits in `halt` most of each frame and the runtime skips to
  the next event.

- The title screen takes A (not Start); the language is chosen there. In the temple, Left opens the map
  and B returns; the first level is the first place on the map.
- A trace through the intro, the temple, the map and the start of the first level (12 600 frames) executed
  18 719 distinct instructions and found 501 function entries.

- `recomp discover` with that trace: about 109 KB of code in 24 of the 128 banks (35 KB of it executed by
  the trace), 2 469 entries, 123 inline tables, no dynamic sites, no problems; every instruction the trace
  ran is in the map.
- With a second trace further into the first level (jumping, enemies, the key, a music coin; 18 400
  frames): 126 KB of code (48 KB executed), 2 664 entries, 126 tables, no dynamic sites, no problems. Two
  tables had been read too far into code the new trace reached; the discovery now ends a table where code
  turns out to start and makes the map again.
- The **attract demo** (no input: after the title screen waits, the game plays scenes by itself, inside a framed screen) ran
  code neither trace had reached: 4 867 places interpreted in 30 000 frames. Its trace adds 217 seeds; the
  map grows to 142 KB of code (71 384 instructions, 3 014 entries, 138 tables), still no dynamic sites and
  no problems, and the demo then runs without interpreted ROM code.

## Hardware accuracy

| Test ROM | Result |
|----------|--------|
| Blargg `cpu_instrs`, `instr_timing`, `mem_timing`, `halt_bug` | pass |
| `cgb-acid2` | pass, identical to the reference image pixel for pixel |
| Blargg `cgb_sound` | 8 of 12: **(open)** 03 (trigger), 05 (sweep details), 09 (wave RAM read while playing), 12 (wave RAM write while playing) |
| mooneye-test-suite (CGB's: no suffix, or `C`/`cgb`; MBC5 only) | 61 of 67. **(open)**: `oam_dma_start` (the bus conflicts while OAM DMA runs); and five that test a CGB running a DMG cartridge (`unused_hwio-C`, `boot_div-cgb0`, `boot_div-cgbABCDE`, `boot_hwio-C`, `boot_regs-cgb`: compatibility mode, which the machine never enters) |

What mooneye taught (2026-12-03), each now in the runtime:

- **An access happens at the start of its machine cycle.** `cycles` already counts the cycle of a memory
  access when the bus sees it; the hardware is caught up only to the cycle before, while interrupts are taken
  at the end of the instruction. The PPU tests that poll STAT and the timer's `rapid_toggle` tell the two
  apart; Blargg's timing tests and every other test agree either way.
- **OAM DMA** takes a cycle to start and 160 to run; the CPU's OAM reads see 0xFF meanwhile and its writes are
  lost, and a restart keeps OAM held through its own start. The instruction timing tests (`call`, `ret`,
  `push`, `rst`, `jp`, `add sp`) measure with this; the bytes are still copied at once.
- **Interrupt dispatch** picks the vector after pushing the return address's high byte and before the low
  byte, so a push onto IE cancels it (`ie_push`).
- **Mode 3 starts at dot 84** of a line (the CGB shows mode 0 for its first four dots, here mode 2), so mode 0
  after 256 dots without objects or scrolling; **VBlank's mode-2 STAT interrupt** comes four dots before VBlank's
  own; the **first line after switching the screen on** has no OAM search (mode 0 until mode 3); the **LY=LYC
  bit** keeps its value while the screen is off. The CPU's **OAM accesses are refused in modes 2 and 3**.
- **TIMA's reload** wins over a TIMA write in the same cycle, and a TMA write in that cycle is loaded too.
- Not done **(open)**: VRAM refused in mode 3 (the lifted code maps VRAM straight; a wrong edge would drop
  writes the game needs, so not before mode 3's length is exact with objects and the window); line 153's
  LY quirk.
- In the game: 51 of the recorded session's 18 400 frames change (two bursts where a coin springs from a
  block another way: the game draws on DIV or LY for chance, read a cycle earlier now); interpreter and
  lifted code stay identical.

- Mode 3 (2026-12-03): 169 dots after STAT shows it (172 of fetching from dot 81) plus SCX mod 8, 6 for the
  window where it begins, and per object (in x order) 6 plus the wait for the background tile under its
  left edge (its pixels right of the edge less 2, once per tile; the first at OAM x 0 waits 5). Fitted
  to mooneye's 105 sprite cases at once; the game never touches VRAM in mode 3 (the pictures with VRAM
  refused are the same).

## Measurements

Headless and unpaced, release build, this machine (16 cores), the scripted run through the first level
(18 400 frames):

| Date | What | Frames a second |
|------|------|-----------------|
| 2026-12-02 | interpreter | 7 600 |
| 2026-12-02 | lifted code, exact (a deadline check per instruction, cycles per access) | 9 300 |
| 2026-12-02 | I/O without a full catch-up unless an event fell due (835 → 440 catch-ups a frame) | 9 700 |
| 2026-12-02 | the PPU decodes a tile row at once, objects only on lines that have some | 11 200 |

| 2026-12-02 | native code (Cranelift), the common instructions inline | 12 300 |
| 2026-12-02 | lifted Rust, the same run without `RC_FRAMEHASH` | 12 900 |
| 2026-12-03 | lifted Rust, after mooneye's timing (accesses at the start of their cycle, OAM DMA held) | 13 400 |
| 2026-12-03 | the same with a 16:9 view drawn every frame (`RC_VIEW=256x144`) | 7 100 |

(The last two without picture hashes: a frame's hash costs about 10 µs.) The dispatcher enters
compiled code 73 times a frame in either; the converter's native code is within 5 % of `rustc`'s.

Where a frame's 90 µs went then (`RC_PROFILE`, which adds two clock reads per catch-up): the PPU 41 µs,
the APU 11 µs, the host 2 µs, the game's code with the runtime's service 36 µs. That is half a percent of
a frame's 16.7 ms here; a phone a few times slower stays in the low percent. The game's own code is no
longer what costs: batching cycles per block or skipping polling loops would save microseconds a frame
and is left until a slower target asks for it.

Most of each frame the game waits in `halt`, which both skip in one step, so these numbers say more about
the waiting than about the code; M5 measures per frame of guest work. The lifted run still interprets RAM
code: about 210 instructions a frame (the routine at `0xFF80`, mostly).

Building the lifted code (2 710 functions, 63 265 instructions, 12 MB of Rust in eight shards): 16 s for a
release build on 16 cores, 400 MB at most. Since the attract demo's seeds: 3 056 functions, 71 384
instructions.

Other back ends (2026-12-03, without picture hashes unless said): Cranelift's code runs the attract demo at
8 900 frames a second with hashes; the WebAssembly module in Node about 6 500 frames a second without
hashes (the recorded session; Node's own hashing of each picture brings it to about 370).

`tiles = smooth` (tiles smoothed with their surroundings, cached), 16 threads here: with the first scaler (4×)
about 0.6 ms of CPU a frame on average over the recorded session, 15 to 20 ms on a frame where the whole
screen is new; with OmniScale (2026-12-03) at 15× (a 4K display) 0.85 ms and at most 27 ms, at 8× 0.6 ms and
16 ms (`smoothing_cost`, `RC_SMOOTH_FACTOR`). About 99 000 textures are made over the session's 18 400
frames, five a frame.

## The Nintendo Switch (homebrew)

Found while porting (2026-12-05; docs/PLAN.md M7 and decision log):

- **std on Horizon/aarch64.** With `os = horizon`, `env = newlib`, std's Unix code builds against
  devkitA64's newlib unchanged; linking it with libnx leaves two symbols missing, `getrandom` and
  `sysconf` (std asks for the page size and the cores). The libc crate (0.2.191, the one std pins)
  knows Horizon as the 32-bit 3DS only: for aarch64 it stops, and its sizes would be wrong. devkitA64's
  headers, by sizeof and offsetof: `struct stat` 104 bytes (`st_mode` at 4, `st_size` 16, `st_atim`
  24, `st_mtim` 40, `st_blksize` 72, `st_blocks` 80), `dev_t`/`ino_t`/`nlink_t` 2 bytes, `off_t`,
  `blksize_t`, `blkcnt_t`, `time_t`, `clockid_t` 8; `struct dirent`'s `d_type` at 2, `d_name` at 3;
  `pthread_t` 8, `pthread_attr_t` 24, `pthread_mutex_t` 12, `pthread_cond_t` 16 (8-aligned),
  `pthread_condattr_t` 8, `pthread_key_t` 4; `CLOCK_REALTIME` 1, `CLOCK_MONOTONIC` 4; `O_CREAT`
  0x200, `O_TRUNC` 0x400, `O_APPEND` 8, `O_EXCL` 0x800, `O_CLOEXEC` 0x40000; `_SC_PAGESIZE` 8,
  `_SC_NPROCESSORS_ONLN` 10. The patched libc's Rust types match each of these (checked by
  compile-time assertions in a scratch crate); std initialises condition variables with
  `pthread_cond_init` on Horizon, so newlib's non-zero `PTHREAD_COND_INITIALIZER` does not matter.
- **The SD card** (libnx's `sdmc:` devoptab) refuses `rename` onto an existing file (`EEXIST`); the save
  removes the old file first there. `dup2` works, so stdout and stderr go to `log.txt`.
- **sdl3-switch's pad**: its gamepad mapping makes the Switch's A SDL's south button and B the east one
  (by label, not by position as SDL's own controllers do); no rumble, no touch, one pad.
- **Ryubing 1.4.0** (headless) runs an `.nro` without keys or firmware, but only one with an asset
  section (one without: "not supported"); libnx's `romfsMountSelf` finds the RomFS there. In Docker the
  host-mapped memory modes abort the guest thread silently; `--memory-manager-mode SoftwarePageTable`
  works. Its OpenGL backend fails under Xvfb (`SDL_GL_SetSwapInterval` unsupported), Vulkan on lavapipe
  works. The game runs at 31 to 39 frames a second there (16 host cores); its keyboard's + is SDL's `+`
  key, which a US layout has not unshifted (an input profile maps it to another key).
- **(open)** The real console: the speed with smoothed tiles on three 1 GHz Cortex-A57 cores, memory in
  applet mode (about 440 MB; the program's use not measured), how the homebrew loaders other
  than hbloader handle the 32 MB `.nro`.
