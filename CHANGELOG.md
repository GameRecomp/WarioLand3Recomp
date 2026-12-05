# Changelog

## Unreleased

- On the Nintendo Switch the tiles are drawn with their pixels as they are by default (`tiles = plain`);
  everywhere else they stay smoothed.
- macOS (an app, Apple silicon and Intel) and iOS (an IPA to sideload) switched on again: the
  converter and the page build them, CI builds their templates.

- **Nintendo Switch** (homebrew): the converter (`recomp convert --system switch`, and the page) builds one
  `.nro` with the game's native code inside the program (no JIT) and your dump in its RomFS; SDL3 with a
  Switch backend, Rust's std built for the Switch. Saves and settings in `sdmc:/switch/WarioLand3Recomp/`.
  Tried in an emulator only so far.

## 1.0.0 (2026-12-05)

The first release: *Wario Land 3* (Game Boy Color) as a native program for Windows, Linux and Android, and in
the browser, built from your own cartridge dump `Wario Land 3 (World) (En,Ja)`.

### The game

- The game's code recompiled ahead of time to native code (Cranelift) and WebAssembly, on a Rust replacement
  for the Color Game Boy (CPU, picture, sound, timer, cartridge with battery saves), held frame for frame to
  the runtime's own interpreter; the hardware passes Blargg's CPU and timing tests, `cgb-acid2` and 61 of
  mooneye's 67 tests for the Color Game Boy.
- Packages for Windows (one `.exe`, x86-64 and ARM64), Linux (AppImage, x86-64 and ARM64) and Android (APK);
  the converter as a program (`recomp convert`) and as a page that also plays the game in the browser. The
  dump never leaves your machine.

### Around it, every one a setting

- Widescreen: as wide or as tall as the window, 16:9, 21:9, zoomed out; the level drawn around the original
  picture, enemies and items alive as far as the view reaches; menus, the map, the treasures and the best
  times keep their frames and bands to the edges.
- Smooth scrolling and objects, in fractions of a pixel between the game's frames.
- Tiles as textures: smoothed by OmniScale at the screen's size, texture packs, the game's text (English and
  Japanese) in a round outline font.
- Music by instruments: the music read note by note from the sound chip, played by a built-in SoundFont
  (GeneralUser GS's instruments) or one of your own.
- Every sprite drawn (no flicker from the ten-a-line limit), LCD colours, frame blending.
- English or Japanese at any time; fast forward; rewind (off by default); gamepads with rumble; touch controls; full screen.
- A settings menu over the game (F1), the settings file with explanations.
- Saves as readable JSON (`WarioLand3.json`), an emulator's `.sav` read; `wl3save` to show and edit them.
- A developer menu: go to any level by day or night, the mini-golf, all ten boss fights and the last one; set
  the coins; a whole game's progress.

### Known limitations

- Not yet played through from start to end on every system; the Windows and Android packages and browsers
  other than Firefox have had the least testing.
- A few sound effects can come out as instruments with music by instruments.
- English and Japanese only; macOS and iOS switched off.
