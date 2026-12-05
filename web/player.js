// SPDX-License-Identifier: MIT
// The browser player: the runtime module (warioland3_web.wasm) and the game's code module
// (code.wasm from the converter, in this browser's storage), one frame per call, paced to the
// Game Boy's 59.73 frames a second. Keyboard, gamepads, touch, sound, saves (OPFS). The settings
// are the window's (WarioLand3Recomp.cfg's text, in local storage) with its menu (F1), drawn and
// laid out by the runtime module; this page draws what it lays out with WebGL 2.
const FRAME_MS = 70224 / 4194304 * 1000;
const BITS = { right: 1, left: 2, up: 4, down: 8, a: 16, b: 32, select: 64, start: 128 };
const KEYS = {
  ArrowRight: 'right', ArrowLeft: 'left', ArrowUp: 'up', ArrowDown: 'down',
  KeyX: 'a', KeyZ: 'b', Enter: 'start', Backspace: 'select', ShiftRight: 'select',
};
const IDLE_MS = 3000;
let idleTimer = 0;
const message = (t) => {
  document.getElementById('message').textContent = t;
  if (t) wake();
};

const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3', { create: true });
const readFile = async (name) => {
  try {
    return new Uint8Array(await (await (await dir.getFileHandle(name)).getFile()).arrayBuffer());
  } catch {
    return null;
  }
};
const writeFile = async (name, data) => {
  const w = await (await dir.getFileHandle(name, { create: true })).createWritable();
  await w.write(data);
  await w.close();
};

// Development: `play.html?rom=URL&code=URL` takes them from there instead (local tests).
const params = new URLSearchParams(location.search);
const fromUrl = async (u) => new Uint8Array(await (await fetch(u)).arrayBuffer());
const rom = params.get('rom') ? await fromUrl(params.get('rom')) : await readFile('rom.gbc');
const codeBytes = params.get('code') ? await fromUrl(params.get('code')) : await readFile('code.wasm');
if (!rom || !codeBytes) {
  message('No game stored in this browser: convert it on the converter page first.');
  throw new Error('nothing stored');
}
// The save: the JSON one (docs/SAVES.md), else the raw cartridge RAM an older page kept (read,
// never written again).
const save = (await readFile('WarioLand3.json')) || (await readFile('WarioLand3.sav'));

const player = await WebAssembly.instantiateStreaming(fetch('warioland3_web.wasm'), {});
const rt = player.instance.exports;

// Smoothing in web workers (tile-worker.js, this module again): the textures a frame's own time
// does not make are smoothed there, or read from their cache, and handed back to the atlas.
// The objects' first, of those the newest; a job older than STALE_FRAMES is dropped (asked for
// again if still wanted).
const STALE_FRAMES = 120;
const tileWorkers = [];
const tileJobs = [];
const tileStats = { jobs: 0, done: 0, dropped: 0, stored: 0 };
try {
  const n = Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));
  for (let i = 0; i < n; i++) {
    const w = new Worker('tile-worker.js');
    w.busy = 0;
    w.postMessage({ op: 'init', module: player.module });
    w.onmessage = (e) => {
      w.busy--;
      const { ticket, rgba } = e.data;
      const p = rt.wl3_scratch(rgba.length);
      new Uint8Array(rt.memory.buffer, p, rgba.length).set(rgba);
      rt.wl3_deliver(ticket, rgba.length);
      tileStats.done++;
      sendTileJobs();
    };
    tileWorkers.push(w);
  }
  rt.wl3_background();
} catch (_) {
  // No workers: the frames smooth it all in their own time, as before.
}
const hex = (v, at) => {
  let h = '';
  for (let i = 7; i >= 0; i--) h += v.getUint8(at + i).toString(16).padStart(2, '0');
  return h;
};
// The atlas's jobs and the textures to keep since the last frame (wl3_take_jobs' layout).
function takeTileJobs() {
  if (!tileWorkers.length) return;
  const len = rt.wl3_take_jobs();
  if (len <= 8) return;
  const bytes = new Uint8Array(rt.memory.buffer, rt.wl3_jobs(), len).slice();
  const v = new DataView(bytes.buffer);
  let at = 4;
  for (let n = v.getUint32(0, true); n > 0; n--) {
    const key = hex(v, at);
    const size = 48 + (bytes[at + 8 + 14] ? 12 * 12 * 4 : 0);
    const job = bytes.slice(at + 8, at + 8 + size);
    const jv = new DataView(job.buffer);
    tileJobs.push({ key, job, ticket: jv.getUint32(0, true), frame: Number(jv.getBigUint64(4, true)), priority: job[12] });
    tileStats.jobs++;
    at += 8 + size;
  }
  let w = 0;
  const stores = v.getUint32(at, true);
  at += 4;
  for (let i = 0; i < stores; i++) {
    const key = hex(v, at);
    const size = v.getUint32(at + 8, true);
    const rgba = bytes.slice(at + 12, at + 12 + size);
    tileWorkers[w++ % tileWorkers.length].postMessage({ op: 'store', key, rgba }, [rgba.buffer]);
    tileStats.stored++;
    at += 12 + size;
  }
  sendTileJobs();
}
// Each worker two jobs at a time: the objects' first, of the same kind the newest.
function sendTileJobs() {
  if (!tileJobs.length) return;
  const now = rt.wl3_atlas_frame();
  for (let i = tileJobs.length - 1; i >= 0; i--) {
    if (tileJobs[i].frame + STALE_FRAMES < now) {
      rt.wl3_deliver(tileJobs[i].ticket, 0);
      tileStats.dropped++;
      tileJobs.splice(i, 1);
    }
  }
  tileJobs.sort((a, b) => b.priority - a.priority || a.ticket - b.ticket);
  for (const w of tileWorkers) {
    while (w.busy < 2 && tileJobs.length) {
      const j = tileJobs.pop();
      w.busy++;
      w.postMessage({ op: 'job', key: j.key, ticket: j.ticket, job: j.job }, [j.job.buffer]);
    }
  }
}
const copyIn = (bytes) => {
  const p = rt.wl3_alloc(bytes.length);
  new Uint8Array(rt.memory.buffer, p, bytes.length).set(bytes);
  return p;
};
const started = rt.wl3_init(copyIn(rom), rom.length, save ? copyIn(save) : 0, save ? save.length : 0);
if (started !== 0) {
  message(started === 2 ? 'The save (WarioLand3.json) could not be read.' : 'The dump could not be read.');
  throw new Error('init');
}

// The game's code: its functions into the player's table, their entries to the runtime.
const code = await WebAssembly.compile(codeBytes);
const entries = new Uint8Array(WebAssembly.Module.customSections(code, 'rc.entries')[0]);
const view = new DataView(entries.buffer);
let count = 0;
for (let i = 0; i < entries.length; i += 8) count = Math.max(count, view.getUint32(i + 4, true) + 1);
const table = rt.__indirect_function_table;
const base = table.length;
table.grow(count);
await WebAssembly.instantiate(code, {
  env: { memory: rt.memory, table, table_base: new WebAssembly.Global({ value: 'i32' }, base) },
  rc: {
    exec: rt.rc_h_exec, service: rt.rc_h_service, call: rt.rc_h_call, halt: rt.rc_h_halt,
    push16: rt.rc_h_push16, pop16: rt.rc_h_pop16, illegal: rt.rc_h_illegal,
      read_slow: rt.rc_h_read_slow, write_slow: rt.rc_h_write_slow, cb_shift: rt.rc_h_cb_shift,
  },
});
rt.wl3_register(copyIn(entries), entries.length / 8, base);

// The settings: the window's file, kept by the browser; the runtime reads and writes it.
const CFG = 'warioland3.cfg';
const textIn = (t) => {
  const b = new TextEncoder().encode(t);
  return [b.length ? copyIn(b) : 0, b.length];
};
const textOut = (p) => new TextDecoder().decode(new Uint8Array(rt.memory.buffer, p, rt.wl3_out_len()).slice());
rt.wl3_settings_load(...textIn(localStorage.getItem(CFG) || ''));
const setting = (i) => rt.wl3_setting(i);
const saveSettings = () => localStorage.setItem(CFG, textOut(rt.wl3_settings_text()));

// Packs: folders of the window's packs/, kept in this browser's storage (packs/NAME/...).
const packsDir = await dir.getDirectoryHandle('packs', { create: true });
async function packNames() {
  const names = [];
  for await (const [n, h] of packsDir.entries()) if (h.kind === 'directory') names.push(n);
  return names.sort();
}
async function tellPacks() {
  rt.wl3_packs(...textIn((await packNames()).join('\n')));
}
// The chosen pack's files into the runtime (and none when there is no such pack).
async function loadPack() {
  const name = textOut(rt.wl3_pack_name());
  let any = 0;
  if (name) {
    try {
      const d = await packsDir.getDirectoryHandle(name);
      for await (const [n, h] of d.entries()) {
        if (h.kind !== 'file') continue;
        const data = new Uint8Array(await (await h.getFile()).arrayBuffer());
        const [np, nl] = textIn(n);
        rt.wl3_pack_file(any ? 0 : 1, np, nl, copyIn(data), data.length);
        any = 1;
      }
    } catch { /* gone: none */ }
  }
  rt.wl3_pack_done(any);
}
await tellPacks();
await loadPack();
const packInput = document.getElementById('pack-input');
document.getElementById('pack-add').onclick = () => packInput.click();
packInput.addEventListener('change', async () => {
  const files = [...packInput.files];
  if (!files.length) return;
  // The folder chosen: its name, its files (pictures, font.ttf, glyphs.txt) without subfolders.
  const name = files[0].webkitRelativePath.split('/')[0] || 'pack';
  const d = await packsDir.getDirectoryHandle(name, { create: true });
  for (const f of files) {
    const parts = f.webkitRelativePath.split('/');
    if (parts.length !== 2) continue;
    const w = await (await d.getFileHandle(parts[1], { create: true })).createWritable();
    await w.write(await f.arrayBuffer());
    await w.close();
  }
  await tellPacks();
  message(`Pack "${name}" added: choose it in the settings (F1, PACK).`);
  packInput.value = '';
});

// The SoundFont for `music = instruments` (the window's music/): one .sf2 file, kept in this
// browser's storage (music/), given to the runtime at the start and when added.
const musicDir = await dir.getDirectoryHandle('music', { create: true });
async function loadSoundFont() {
  for await (const [n, h] of musicDir.entries()) {
    if (h.kind !== 'file' || !n.toLowerCase().endsWith('.sf2')) continue;
    const data = new Uint8Array(await (await h.getFile()).arrayBuffer());
    // The runtime takes the copy over (and frees it once read).
    return rt.wl3_soundfont(copyIn(data), data.length) === 1;
  }
  return false;
}
await loadSoundFont();
const soundFontInput = document.getElementById('soundfont-input');
document.getElementById('soundfont-add').onclick = () => soundFontInput.click();
soundFontInput.addEventListener('change', async () => {
  const f = soundFontInput.files[0];
  soundFontInput.value = '';
  if (!f) return;
  const old = [];
  for await (const [n] of musicDir.entries()) old.push(n);
  for (const n of old) await musicDir.removeEntry(n);
  const w = await (await musicDir.getFileHandle(f.name.toLowerCase().endsWith('.sf2') ? f.name : `${f.name}.sf2`, { create: true })).createWritable();
  await w.write(await f.arrayBuffer());
  await w.close();
  message(await loadSoundFont()
    ? `SoundFont "${f.name}" added: choose MUSIC INSTRUMENTS in the settings (F1).`
    : `"${f.name}" is no SoundFont 2 file the player can read.`);
});

// Input.
let keys = 0;
let fast = false;
// Rewind (the setting): R, a gamepad's left trigger, the on-screen button in the top left corner.
let rewindKey = false;
let rewindPad = false;
const rewindOn = () => setting(7) === 1;
let menuOpen = false;
// The menu's commands (wl3_menu): 0 open/close, 1 up, 2 down, 3 left, 4 right, 5 confirm, 6 back.
async function menu(cmd) {
  const r = rt.wl3_menu(cmd);
  menuOpen = (r & 1) !== 0;
  if (r & 4) saveSettings();
  if (r & 8) await loadPack();
  if (r & 2) applySettings();
  if (menuOpen) keys = 0;
}
const MENU_KEYS = {
  ArrowUp: 1, ArrowDown: 2, ArrowLeft: 3, ArrowRight: 4, Enter: 5, NumpadEnter: 5, KeyX: 5, Escape: 6, KeyZ: 6, Backspace: 6,
};
function toggleFull() {
  if (document.fullscreenElement) document.exitFullscreen(); else document.documentElement.requestFullscreen();
}
// What the page itself does of the settings: full screen, the frames a second.
function applySettings() {
  const full = setting(4) === 1;
  if (full !== !!document.fullscreenElement) toggleFull();
  document.getElementById('fps').hidden = setting(0) !== 1;
}
document.addEventListener('fullscreenchange', () => rt.wl3_set_fullscreen(document.fullscreenElement ? 1 : 0));
document.getElementById('settings-open').onclick = () => menu(0);
document.getElementById('full').onclick = toggleFull;
document.getElementById('back').onclick = () => { location.href = 'index.html'; };

addEventListener('keydown', (e) => {
  if (e.code === 'F1') { menu(0); e.preventDefault(); return; }
  if (menuOpen) {
    if (MENU_KEYS[e.code]) { menu(MENU_KEYS[e.code]); e.preventDefault(); }
    return;
  }
  if (KEYS[e.code]) { keys |= BITS[KEYS[e.code]]; e.preventDefault(); }
  if (e.code === 'Tab') { fast = true; e.preventDefault(); }
  if (e.code === 'KeyR') { rewindKey = true; e.preventDefault(); }
  if (e.code === 'F11') { toggleFull(); e.preventDefault(); }
});
addEventListener('keyup', (e) => {
  if (KEYS[e.code]) keys &= ~BITS[KEYS[e.code]];
  if (e.code === 'Tab') fast = false;
  if (e.code === 'KeyR') rewindKey = false;
});
addEventListener('blur', () => { keys = 0; fast = false; rewindKey = false; });

// Rumble (the setting; the game module says when): a gamepad's two motors where the browser
// offers them, else the phone's vibration once the screen was touched.
function rumble(r) {
  const strong = (r >>> 24) / 255, weak = ((r >>> 16) & 255) / 255, ms = r & 0xffff;
  let pads = 0;
  for (const p of navigator.getGamepads ? navigator.getGamepads() : []) {
    const v = p && p.vibrationActuator;
    if (!v || !v.playEffect) continue;
    v.playEffect('dual-rumble', { duration: ms, strongMagnitude: strong, weakMagnitude: weak }).catch(() => {});
    pads++;
  }
  if (!pads && touchSeen && navigator.vibrate) navigator.vibrate(ms);
}

// Gamepads (the standard mapping): as the window's, A by position or by label; Back and Start
// together open the menu, which the d-pad, A and B work.
function gamepads() {
  let b = 0;
  let menuCombo = false;
  const labels = setting(6) === 1;
  rewindPad = false;
  for (const p of navigator.getGamepads ? navigator.getGamepads() : []) {
    if (!p || p.mapping !== 'standard') continue;
    const on = (i) => p.buttons[i] && p.buttons[i].pressed;
    if (on(labels ? 0 : 1)) b |= BITS.a;
    if (on(labels ? 1 : 0) || on(2)) b |= BITS.b;
    if (on(9)) b |= BITS.start;
    if (on(8)) b |= BITS.select;
    if (on(12) || p.axes[1] < -0.5) b |= BITS.up;
    if (on(13) || p.axes[1] > 0.5) b |= BITS.down;
    if (on(14) || p.axes[0] < -0.5) b |= BITS.left;
    if (on(15) || p.axes[0] > 0.5) b |= BITS.right;
    if (on(7)) fast = true;
    if (on(6)) rewindPad = true;
    if (on(8) && on(9)) menuCombo = true;
  }
  return [b, menuCombo];
}

// Touch: rc_platform::touch's layout (the pad, A, B, Select, Start, the menu's button in the top
// right corner, the rewind button in the top left one with the setting), drawn on the overlay once
// a finger touches the screen.
const overlay = document.getElementById('overlay');
const octx = overlay.getContext('2d');
const fingers = new Map();
let touchSeen = false;
const MENU_BUTTON = 256;
const REWIND_BUTTON = 512;
function layout() {
  const w = overlay.width;
  const h = overlay.height;
  const u = Math.min(w, h) / 8;
  return [
    { x: 2 * u, y: h - 2.2 * u, r: 1.5 * u, pad: true },
    { x: w - 1.3 * u, y: h - 3 * u, r: 0.75 * u, bit: BITS.a },
    { x: w - 3 * u, y: h - 1.8 * u, r: 0.75 * u, bit: BITS.b },
    { x: w / 2 - u, y: h - 0.6 * u, r: 0.45 * u, bit: BITS.select },
    { x: w / 2 + u, y: h - 0.6 * u, r: 0.45 * u, bit: BITS.start },
    { x: w - 1.2 * u, y: 1.2 * u, r: 0.5 * u, bit: MENU_BUTTON },
    ...(rewindOn() && !menuOpen ? [{ x: 1.2 * u, y: 1.2 * u, r: 0.5 * u, bit: REWIND_BUTTON }] : []),
  ];
}
function press(x, y) {
  for (const c of layout()) {
    const dx = x - c.x;
    const dy = y - c.y;
    const d = Math.hypot(dx, dy);
    if (c.pad) {
      if (d <= c.r * 1.4 && d >= c.r * 0.2) {
        const a = Math.atan2(dy, dx) * 180 / Math.PI;
        let b = 0;
        if (a >= -67.5 && a <= 67.5) b |= BITS.right;
        if (a > 112.5 || a < -112.5) b |= BITS.left;
        if (a >= 22.5 && a <= 157.5) b |= BITS.down;
        if (a >= -157.5 && a <= -22.5) b |= BITS.up;
        return b;
      }
    } else if (d <= c.r * 1.2) {
      return c.bit;
    }
  }
  return 0;
}
const touchShown = () => setting(3) === 1 || (setting(3) === 0 && touchSeen);
const touchButtons = () => (setting(3) === 2
  ? 0 : [...fingers.values()].reduce((b, [x, y]) => b | press(x, y), 0));
function onTouch(e) {
  touchSeen = true;
  const k = devicePixelRatio;
  fingers.clear();
  for (const t of e.touches) fingers.set(t.identifier, [t.clientX * k, t.clientY * k]);
  if (e.target.tagName !== 'BUTTON') e.preventDefault();
}
for (const ev of ['touchstart', 'touchmove', 'touchend', 'touchcancel']) {
  addEventListener(ev, onTouch, { passive: false });
}
function drawTouch(pressed) {
  overlay.width = innerWidth * devicePixelRatio;
  overlay.height = innerHeight * devicePixelRatio;
  octx.clearRect(0, 0, overlay.width, overlay.height);
  if (!touchShown()) return;
  for (const c of layout()) {
    const on = c.pad ? pressed & 15 : pressed & c.bit;
    octx.fillStyle = `rgba(255,255,255,${on ? 0.45 : 0.22})`;
    octx.beginPath();
    octx.arc(c.x, c.y, c.r, 0, Math.PI * 2);
    octx.fill();
    if (c.bit === MENU_BUTTON) {
      // Three lines: the menu.
      octx.fillStyle = 'rgba(255,255,255,0.8)';
      for (const k of [-1, 0, 1]) octx.fillRect(c.x - c.r * 0.5, c.y + k * c.r * 0.35 - c.r * 0.07, c.r, c.r * 0.14);
    }
    if (c.bit === REWIND_BUTTON) {
      // Two triangles pointing left: going back (rc_platform::touch::REWIND_ARROWS).
      octx.fillStyle = 'rgba(255,255,255,0.6)';
      for (const [tip, back] of [[-0.5, 0], [0, 0.5]]) {
        octx.beginPath();
        octx.moveTo(c.x + tip * c.r, c.y);
        octx.lineTo(c.x + back * c.r, c.y - 0.35 * c.r);
        octx.lineTo(c.x + back * c.r, c.y + 0.35 * c.r);
        octx.fill();
      }
    }
  }
}

// Sound: started by a click or key (browsers allow it only then); the button turns it off and on
// (kept in the browser).
const MUTED = 'warioland3.muted';
let muted = localStorage.getItem(MUTED) === '1';
let sound = null;
let soundCtx = null;
let soundStarting = null;
const soundButton = document.getElementById('sound');
function showSound() {
  const on = soundCtx && soundCtx.state === 'running' && !muted;
  soundButton.textContent = on ? 'Sound: on' : 'Sound: off';
}
function startSound() {
  if (soundStarting) return soundStarting;
  // The context is made in the click or key's own handler, before any await.
  const ctx = new AudioContext({ sampleRate: 48000 });
  soundCtx = ctx;
  ctx.onstatechange = showSound;
  soundStarting = (async () => {
    await ctx.audioWorklet.addModule('audio-worklet.js');
    const node = new AudioWorkletNode(ctx, 'game-sound', { outputChannelCount: [2] });
    node.connect(ctx.destination);
    sound = node;
    if (muted) await ctx.suspend(); else await ctx.resume();
    showSound();
  })().catch((e) => {
    message(`No sound: ${e.message || e}`);
  });
  return soundStarting;
}
function firstGesture(e) {
  if (e.target === soundButton) return; // the button decides itself
  if (!muted && !soundCtx) startSound();
  else if (!muted && soundCtx.state !== 'running') soundCtx.resume();
}
for (const ev of ['keydown', 'pointerdown', 'touchstart']) addEventListener(ev, firstGesture, { once: true });
soundButton.onclick = async () => {
  // Off when it plays; on when it does not (muted, or not started yet).
  muted = !muted && soundCtx !== null && soundCtx.state === 'running';
  localStorage.setItem(MUTED, muted ? '1' : '0');
  if (!soundCtx) await startSound();
  else if (muted) await soundCtx.suspend();
  else await soundCtx.resume();
  showSound();
};
showSound();

// The buttons and the line of keys: hidden (with the pointer) after a few seconds without the
// mouse moving; shown again by moving it, or by a tap outside the touch controls.
function wake() {
  document.body.classList.remove('idle');
  clearTimeout(idleTimer);
  idleTimer = setTimeout(() => document.body.classList.add('idle'), IDLE_MS);
}
addEventListener('mousemove', wake);
addEventListener('pointerdown', (e) => {
  if (e.pointerType === 'mouse') wake();
});
addEventListener('touchstart', (e) => {
  const k = devicePixelRatio;
  const t = e.changedTouches[0];
  if (e.target.tagName === 'BUTTON' || !touchShown() || (t && press(t.clientX * k, t.clientY * k) === 0)) wake();
});
wake();

// Drawing: WebGL 2, textured rectangles and the atlas's quads in the page's pixels.
const canvas = document.getElementById('screen');
const gl = canvas.getContext('webgl2', { antialias: false, alpha: false, preserveDrawingBuffer: true });
if (!gl) {
  message('This browser has no WebGL 2.');
  throw new Error('webgl2');
}
function shader(type, src) {
  const s = gl.createShader(type);
  gl.shaderSource(s, src);
  gl.compileShader(s);
  if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
  return s;
}
const prog = gl.createProgram();
gl.attachShader(prog, shader(gl.VERTEX_SHADER, `#version 300 es
in vec2 pos; in vec2 uv; uniform vec2 size; out vec2 t;
void main() { t = uv; gl_Position = vec4(pos / size * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0); }`));
gl.attachShader(prog, shader(gl.FRAGMENT_SHADER, `#version 300 es
precision mediump float; in vec2 t; uniform sampler2D tex; out vec4 c;
void main() { c = texture(tex, t); }`));
gl.linkProgram(prog);
gl.useProgram(prog);
const uSize = gl.getUniformLocation(prog, 'size');
const vbo = gl.createBuffer();
const ibo = gl.createBuffer();
const vao = gl.createVertexArray();
gl.bindVertexArray(vao);
gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibo);
for (const [name, at] of [['pos', 0], ['uv', 8]]) {
  const l = gl.getAttribLocation(prog, name);
  gl.enableVertexAttribArray(l);
  gl.vertexAttribPointer(l, 2, gl.FLOAT, false, 16, at);
}
gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
function texture(w, h) {
  const t = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, t);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.NEAREST], [gl.TEXTURE_MAG_FILTER, gl.NEAREST],
    [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  return t;
}
// The atlas's size follows the size tiles are drawn at (OmniScale makes them that large):
// asked after every present, the texture made again when it changed.
let atlasInfo = 0;
let ATLAS = 0;
let SLOT = 0;
let atlasTex = null;
function fitAtlas() {
  const info = rt.wl3_atlas_size();
  if (info === atlasInfo && atlasTex) return;
  atlasInfo = info;
  ATLAS = info >>> 16;
  SLOT = info & 0xffff;
  if (atlasTex) gl.deleteTexture(atlasTex);
  atlasTex = texture(ATLAS, ATLAS);
}
const menuTex = texture(160, 144);
// The screen with its objects between two places, 4 times finer (smoothing).
const movedTex = texture(640, 576);
let baseTex = null;
let baseSize = [0, 0];
let indexCount = 0;
function quadIndices(n) {
  if (n <= indexCount) return;
  indexCount = Math.max(n, indexCount * 2, 1024);
  const idx = new Uint32Array(indexCount * 6);
  for (let q = 0; q < indexCount; q++) idx.set([q * 4, q * 4 + 1, q * 4 + 2, q * 4, q * 4 + 2, q * 4 + 3], q * 6);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, idx, gl.STATIC_DRAW);
}
// A rectangle of `tex`: the part (u0, v0)–(u1, v1) at (x, y, w, h).
function rect(tex, [x, y, w, h], [u0, v0, u1, v1]) {
  gl.bindTexture(gl.TEXTURE_2D, tex);
  quadIndices(1);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([
    x, y, u0, v0, x + w, y, u1, v0, x + w, y + h, u1, v1, x, y + h, u0, v1]), gl.STREAM_DRAW);
  gl.drawElements(gl.TRIANGLES, 6, gl.UNSIGNED_INT, 0);
}
let lastScene = null;
// The canvas in the screen's own pixels, as the browser lays it out: from innerWidth times the
// pixel ratio (a fraction at 125 % or 150 %) it may be a pixel or two off, and the browser then
// stretches the picture, doubling a row here and there (lines across smoothed tiles).
let devicePixels = null;
try {
  new ResizeObserver((entries) => {
    const b = entries[0].devicePixelContentBoxSize;
    if (b && b[0]) devicePixels = [b[0].inlineSize, b[0].blockSize];
  }).observe(canvas, { box: 'device-pixel-content-box' });
} catch (_) { /* older browsers: the estimate below */ }
function draw(t) {
  const [W, H] = devicePixels
    || [Math.round(canvas.clientWidth * devicePixelRatio), Math.round(canvas.clientHeight * devicePixelRatio)];
  if (canvas.width !== W || canvas.height !== H) {
    canvas.width = W;
    canvas.height = H;
  }
  // With the touch pad shown, no taller view than the screen's: the pad keeps the room under
  // the picture (a phone held upright).
  rt.wl3_display(touchShown() ? Math.max(W / H, 160 / 144) : W / H, refresh);
  const n = rt.wl3_present(t, W, H);
  takeTileJobs();
  const sc = new Float32Array(rt.memory.buffer, rt.wl3_scene(), n).slice();
  lastScene = sc;
  const [bw, bh] = [sc[0], sc[1]];
  gl.viewport(0, 0, W, H);
  gl.uniform2f(uSize, W, H);
  gl.clearColor(0, 0, 0, 1);
  gl.clear(gl.COLOR_BUFFER_BIT);
  gl.disable(gl.BLEND);
  if (sc[10]) {
    if (!baseTex || baseSize[0] !== bw || baseSize[1] !== bh) {
      if (baseTex) gl.deleteTexture(baseTex);
      baseTex = texture(bw, bh);
      baseSize = [bw, bh];
    }
    gl.bindTexture(gl.TEXTURE_2D, baseTex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, bw, bh, gl.RGBA, gl.UNSIGNED_BYTE,
      new Uint8Array(rt.memory.buffer, rt.wl3_base(), bw * bh * 4));
    const [sx, sy, sw, sh] = [sc[2], sc[3], sc[4], sc[5]];
    rect(baseTex, [sc[6], sc[7], sc[8], sc[9]], [sx / bw, sy / bh, (sx + sw) / bw, (sy + sh) / bh]);
  }
  if (sc[22]) {
    gl.bindTexture(gl.TEXTURE_2D, movedTex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 640, 576, gl.RGBA, gl.UNSIGNED_BYTE,
      new Uint8Array(rt.memory.buffer, rt.wl3_moved(), 640 * 576 * 4));
    gl.enable(gl.SCISSOR_TEST);
    gl.scissor(Math.round(sc[11]), Math.round(H - sc[12] - sc[14]), Math.round(sc[13]), Math.round(sc[14]));
    rect(movedTex, [sc[23], sc[24], sc[25], sc[26]], [0, 0, 1, 1]);
    gl.disable(gl.SCISSOR_TEST);
  }
  const quads = sc[15];
  const uploads = sc[16];
  if (quads || uploads) fitAtlas();
  if (uploads) {
    gl.bindTexture(gl.TEXTURE_2D, atlasTex);
    const p = rt.wl3_uploads();
    const size = 4 + SLOT * SLOT * 4;
    // Slots a row, whole ones as the atlas counts them (Atlas::slot_origin): a slot of 40 or 48
    // pixels (factor 5 or 6) does not divide the atlas's side.
    const row = Math.floor(ATLAS / SLOT);
    for (let i = 0; i < uploads; i++) {
      const slot = new DataView(rt.memory.buffer, p + i * size, 4).getUint32(0, true);
      const sx = (slot % row) * SLOT;
      const sy = Math.floor(slot / row) * SLOT;
      gl.texSubImage2D(gl.TEXTURE_2D, 0, sx, sy, SLOT, SLOT, gl.RGBA, gl.UNSIGNED_BYTE,
        new Uint8Array(rt.memory.buffer, p + i * size + 4, SLOT * SLOT * 4));
    }
  }
  if (quads) {
    gl.enable(gl.BLEND);
    gl.enable(gl.SCISSOR_TEST);
    const [cx, cy, cw, ch] = [sc[11], sc[12], sc[13], sc[14]];
    gl.scissor(Math.round(cx), Math.round(H - cy - ch), Math.round(cw), Math.round(ch));
    gl.bindTexture(gl.TEXTURE_2D, atlasTex);
    quadIndices(quads);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(rt.memory.buffer, rt.wl3_corners(), quads * 16), gl.STREAM_DRAW);
    gl.drawElements(gl.TRIANGLES, quads * 6, gl.UNSIGNED_INT, 0);
    gl.disable(gl.SCISSOR_TEST);
  }
  if (sc[17]) {
    gl.enable(gl.BLEND);
    gl.bindTexture(gl.TEXTURE_2D, menuTex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 160, 144, gl.RGBA, gl.UNSIGNED_BYTE,
      new Uint8Array(rt.memory.buffer, rt.wl3_menu_pixels(), 160 * 144 * 4));
    rect(menuTex, [sc[18], sc[19], sc[20], sc[21]], [0, 0, 1, 1]);
  }
}

// The display's refresh rate, from the animation frames (for smoothing between frames).
let refresh = 60;
const gaps = [];
function measure(dt) {
  gaps.push(dt);
  if (gaps.length > 60) gaps.shift();
  if (gaps.length >= 30) {
    const sorted = [...gaps].sort((a, b) => a - b);
    refresh = 1000 / sorted[gaps.length >> 1];
  }
}

// The game's frames a second (show_fps), counted over half a second.
const fpsBox = document.getElementById('fps');
let fpsFrames = 0;
let fpsSince = performance.now();
// The pictures drawn a second beside it: the display's rate, which the browser chooses (a phone's
// browser may keep a page at 60 Hz on a 120 Hz screen).
let fpsPictures = 0;
function countFps(runs) {
  fpsFrames += runs;
  fpsPictures++;
  const now = performance.now();
  if (now - fpsSince >= 500) {
    const k = 1000 / (now - fpsSince);
    fpsBox.textContent = `${Math.round(fpsFrames * k)} FPS ${Math.round(fpsPictures * k)} Hz`;
    fpsFrames = 0;
    fpsPictures = 0;
    fpsSince = now;
  }
}

// Saving: one write at a time; a save asked for meanwhile follows it.
let saving = false;
let again = false;
function keep() {
  if (replaced) return;
  if (saving) {
    again = true;
    return;
  }
  saving = true;
  const p = rt.wl3_save_json(Date.now() / 1000);
  const data = new Uint8Array(rt.memory.buffer, p, rt.wl3_save_json_len()).slice();
  writeFile('WarioLand3.json', data).finally(() => {
    saving = false;
    if (again) {
      again = false;
      keep();
    }
  });
}

// The save as a file: exported as the JSON save; imported from the JSON save or a cartridge's raw
// .sav (another emulator's), which then replaces the browser's and starts the game again.
const saveMenu = document.getElementById('save-menu');
const saveInput = document.getElementById('save-input');
let replaced = false;
document.getElementById('save-file').onclick = () => { saveMenu.hidden = !saveMenu.hidden; };
document.getElementById('save-export').onclick = async () => {
  saveMenu.hidden = true;
  let data = await readFile('WarioLand3.json');
  if (!data) {
    const p = rt.wl3_save_json(Date.now() / 1000);
    data = p ? new Uint8Array(rt.memory.buffer, p, rt.wl3_save_json_len()).slice() : null;
  }
  if (!data) {
    message('There is no save to export yet.');
    return;
  }
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([data], { type: 'application/json' }));
  a.download = 'WarioLand3.json';
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 10000);
};
document.getElementById('save-import').onclick = () => {
  saveMenu.hidden = true;
  saveInput.value = '';
  saveInput.click();
};
saveInput.onchange = async () => {
  const f = saveInput.files[0];
  if (!f) return;
  const given = new Uint8Array(await f.arrayBuffer());
  const p = rt.wl3_import_save(copyIn(given), given.length, Date.now() / 1000);
  if (!p) {
    message(`"${f.name}" is no Wario Land 3 save (WarioLand3.json, or 32 KiB of cartridge RAM).`);
    return;
  }
  if (!confirm(`Replace the save in this browser with "${f.name}"? The game starts again.`)) return;
  const json = new Uint8Array(rt.memory.buffer, p, rt.wl3_save_json_len()).slice();
  replaced = true; // the running game keeps no more over it
  while (saving) await new Promise((r) => setTimeout(r, 20));
  await writeFile('WarioLand3.json', json);
  location.reload();
};

// The loop.
applySettings();
let last = performance.now();
let owed = 0;
let lastTouched = 0;
let lastPad = 0;
let lastCombo = false;
// Edges of buttons as menu commands (the pad's d-pad, A and B).
function menuEdges(now, before) {
  const edge = now & ~before;
  for (const [bit, cmd] of [[BITS.up, 1], [BITS.down, 2], [BITS.left, 3], [BITS.right, 4], [BITS.a, 5], [BITS.b, 6]]) {
    if (edge & bit) menu(cmd);
  }
}
function frame(now) {
  measure(now - last);
  owed += now - last;
  last = now;
  if (owed > 250) owed = FRAME_MS; // the tab was away: carry on, not catch up
  const [pad, combo] = gamepads();
  const touched = touchButtons();
  // Start and Select together on the on-screen pad, the menu's button, Back and Start on a
  // gamepad: the menu (as the window's).
  const both = BITS.start | BITS.select;
  const touchCombo = (touched & both) === both && (touched & ~lastTouched & both);
  const tapped = (touched & MENU_BUTTON) && !(lastTouched & MENU_BUTTON);
  if (touchCombo || tapped || (combo && !lastCombo)) menu(0);
  else if (menuOpen) {
    menuEdges(pad & ~both, lastPad & ~both);
    menuEdges(touched & 0xff & ~both, lastTouched & 0xff & ~both);
  }
  lastTouched = touched;
  lastPad = pad;
  lastCombo = combo;
  const pressed = (keys | pad | touched) & 0xff;
  if (setting(1) !== 1) fast = false;
  const rewind = rewindOn() && (rewindKey || rewindPad || (touched & REWIND_BUTTON) !== 0);
  if (menuOpen) {
    // The game waits while the menu is open (and the count of frames starts again).
    owed = 0;
    fpsFrames = 0;
    fpsPictures = 0;
    fpsSince = performance.now();
  } else {
    let runs = fast ? 8 : 0;
    while (!fast && owed >= FRAME_MS && runs < 3) {
      owed -= FRAME_MS;
      runs++;
    }
    countFps(runs);
    for (let i = 0; i < runs; i++) {
      rt.wl3_frame(pressed, (fast ? 1 : 0) | (rewind ? 2 : 0));
      if (sound && !muted && !fast) {
        const n = rt.wl3_audio_len();
        if (n > 0) {
          const p = rt.wl3_audio();
          const s = new Int16Array(rt.memory.buffer, p, n);
          const f = new Float32Array(n);
          const v = setting(2) / 100 / 32768;
          for (let j = 0; j < n; j++) f[j] = s[j] * v;
          sound.port.postMessage(f, [f.buffer]);
        }
      }
      rt.wl3_audio_clear();
    }
    if (rt.wl3_sram_dirty()) keep();
    const r = rt.wl3_rumble();
    if (r) rumble(r);
  }
  // Between the frame before and this one (smoothing: on a display no faster than the game the
  // runtime draws each frame half way from the one before).
  draw(Math.min(1, owed / FRAME_MS));
  drawTouch(pressed | (touched & (MENU_BUTTON | REWIND_BUTTON)));
  requestAnimationFrame(frame);
}
// For tests: whether the menu is open, the settings' text.
window.__player = {
  menuOpen: () => menuOpen, settings: () => textOut(rt.wl3_settings_text()), setting, scene: () => [...lastScene],
  tiles: () => ({ ...tileStats, workers: tileWorkers.length, waiting: tileJobs.length }),
};
setTimeout(() => message(''), 6000);
requestAnimationFrame(frame);
