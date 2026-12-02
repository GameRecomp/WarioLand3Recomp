// SPDX-License-Identifier: MIT
//! The browser player's runtime module (docs/PLAN.md, M8), as TechnoMageRecomp's
//! `technomage-web`: the runtime and the hardware built for `wasm32-unknown-unknown` with plain
//! imports from `web/player.js` (no SDL, no wasm-bindgen). The game's code is a second module
//! made by the converter page (`rc-emit-wasm`); the guest runs as a JSPI coroutine that gives way
//! at every VBlank, when the page shows the picture and feeds input and sound.
