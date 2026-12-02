# web/

The converter page and the browser player (docs/PLAN.md, M8), taken over from TechnoMageRecomp:

- `index.html`, `app.js`, `worker.js`: the player picks their dump (or a zip holding it); the worker identifies
  and converts it (`rc-web`), offers a package for every system of `platforms.json`, or stores the game in the
  browser (OPFS) to play it here. There is no download: the game is Nintendo's.
- `play.html`, `play.js`, `player.js`: the player: the runtime module (`warioland3-web`) and the game's code
  module (`rc-emit-wasm`), the guest as a JSPI coroutine giving way at each frame, the picture on a canvas,
  keyboard, gamepads, touch, an `AudioWorklet`, the battery RAM in OPFS.

Nothing of the game is ever part of the site.
