// SPDX-License-Identifier: MIT
//! Packages that run without a compiler (docs/PLAN.md, M7), as TechnoMageRecomp's converter makes
//! them: a shell template (the program without lifted code, SDL3 linked in, built by CI per
//! system) with the game's native code and the player's own cartridge image in `data/`: a zip
//! (Windows), an AppImage (Linux), an app bundle (macOS), an APK (Android) or an IPA (iOS).
//! Nothing here touches the file system, so the same crate runs on the converter page.
