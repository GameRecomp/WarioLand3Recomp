// SPDX-License-Identifier: MIT
// The browser player: the runtime module (warioland3_web.wasm) and the game's code module
// (code.wasm from the converter, in this browser's storage), one frame per call, paced to the
// Game Boy's 59.73 frames a second. Keyboard, gamepads, touch, sound, saves (OPFS).
const FRAME_MS = 70224 / 4194304 * 1000;
const BITS = { right: 1, left: 2, up: 4, down: 8, a: 16, b: 32, select: 64, start: 128 };
const KEYS = {
  ArrowRight: 'right', ArrowLeft: 'left', ArrowUp: 'up', ArrowDown: 'down',
  KeyX: 'a', KeyZ: 'b', Enter: 'start', Backspace: 'select', ShiftRight: 'select',
};
const message = (t) => { document.getElementById('message').textContent = t; };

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

// Input.
let keys = 0;
let fast = false;
// Settings, remembered by the browser: the original unless chosen otherwise (as the window's
// WarioLand3Recomp.cfg; fast forward is on, as it leaves the game as it is).
const DEFAULTS = {
  colors: 'raw', frame_blend: false, integer_scale: false, volume: 100, touch: 'auto', fast_forward: true,
  show_fps: false,
};
const settings = { ...DEFAULTS };
try {
  Object.assign(settings, JSON.parse(localStorage.getItem('warioland3.settings') || '{}'));
} catch (_) { /* the defaults */ }
// The bar's earlier fast-forward switch.
if (localStorage.getItem('warioland3.fast_forward') === 'off') settings.fast_forward = false;
const saveSettings = () => localStorage.setItem('warioland3.settings', JSON.stringify(settings));
const ffButton = document.getElementById('ff');
const dialog = document.getElementById('settings');
const form = dialog.querySelector('form');
function applySettings() {
  ffButton.textContent = `Fast forward: ${settings.fast_forward ? 'on' : 'off'}`;
  if (rt.wl3_set_colors) rt.wl3_set_colors(settings.colors === 'lcd' ? 1 : 0);
  fpsBox.hidden = !settings.show_fps;
  fitScreen();
}
// show_fps: the game's frames run, counted over half a second.
const fpsBox = document.getElementById('fps');
let fpsFrames = 0;
let fpsSince = performance.now();
function countFps(runs) {
  fpsFrames += runs;
  const now = performance.now();
  if (now - fpsSince >= 500) {
    fpsBox.textContent = `${Math.round(fpsFrames * 1000 / (now - fpsSince))} FPS`;
    fpsFrames = 0;
    fpsSince = now;
  }
}
function showSettings() {
  for (const el of form.elements) {
    if (!el.name) continue;
    if (el.type === 'checkbox') el.checked = !!settings[el.name]; else el.value = String(settings[el.name]);
  }
}
form.addEventListener('input', () => {
  for (const el of form.elements) {
    if (!el.name) continue;
    if (el.type === 'checkbox') settings[el.name] = el.checked;
    else if (el.type === 'range') settings[el.name] = Number(el.value);
    else settings[el.name] = el.value;
  }
  saveSettings();
  applySettings();
});
function toggleSettings() {
  if (dialog.open) { dialog.close(); return; }
  showSettings();
  keys = 0;
  dialog.showModal();
}
document.getElementById('settings-open').onclick = toggleSettings;
ffButton.addEventListener('click', () => {
  settings.fast_forward = !settings.fast_forward;
  saveSettings();
  applySettings();
});
// Whole pixels: the picture in the largest whole multiple that fits.
function fitScreen() {
  const el = document.getElementById('screen');
  if (!settings.integer_scale) { el.style.width = ''; return; }
  const k = Math.max(1, Math.floor(Math.min(innerWidth / 160, innerHeight / 144)));
  el.style.width = `${160 * k}px`;
}
addEventListener('resize', fitScreen);

addEventListener('keydown', (e) => {
  if (e.code === 'F1') { toggleSettings(); e.preventDefault(); return; }
  if (dialog.open) return;
  if (KEYS[e.code]) { keys |= BITS[KEYS[e.code]]; e.preventDefault(); }
  if (e.code === 'Tab') { fast = true; e.preventDefault(); }
  if (e.code === 'F11') { toggleFull(); e.preventDefault(); }
});
addEventListener('keyup', (e) => {
  if (KEYS[e.code]) keys &= ~BITS[KEYS[e.code]];
  if (e.code === 'Tab') fast = false;
});
addEventListener('blur', () => { keys = 0; fast = false; });

function gamepads() {
  let b = 0;
  for (const p of navigator.getGamepads ? navigator.getGamepads() : []) {
    if (!p || p.mapping !== 'standard') continue;
    const on = (i) => p.buttons[i] && p.buttons[i].pressed;
    // By position, as on the Game Boy: A is the right face button, B the bottom one.
    if (on(1)) b |= BITS.a;
    if (on(0) || on(2)) b |= BITS.b;
    if (on(9)) b |= BITS.start;
    if (on(8)) b |= BITS.select;
    if (on(12) || p.axes[1] < -0.5) b |= BITS.up;
    if (on(13) || p.axes[1] > 0.5) b |= BITS.down;
    if (on(14) || p.axes[0] < -0.5) b |= BITS.left;
    if (on(15) || p.axes[0] > 0.5) b |= BITS.right;
    if (on(7)) fast = true;
  }
  return b;
}

// Touch: rc_platform::touch's layout, drawn on the overlay once a finger touches the screen.
const overlay = document.getElementById('overlay');
const octx = overlay.getContext('2d');
const fingers = new Map();
let touchSeen = false;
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
const touchButtons = () => (settings.touch === 'off'
  ? 0 : [...fingers.values()].reduce((b, [x, y]) => b | press(x, y), 0));
function onTouch(e) {
  touchSeen = true;
  const k = devicePixelRatio;
  fingers.clear();
  for (const t of e.touches) fingers.set(t.identifier, [t.clientX * k, t.clientY * k]);
  if (!dialog.open) e.preventDefault();
}
for (const ev of ['touchstart', 'touchmove', 'touchend', 'touchcancel']) {
  addEventListener(ev, onTouch, { passive: false });
}
function drawTouch(pressed) {
  overlay.width = innerWidth * devicePixelRatio;
  overlay.height = innerHeight * devicePixelRatio;
  overlay.style.width = `${innerWidth}px`;
  overlay.style.height = `${innerHeight}px`;
  octx.clearRect(0, 0, overlay.width, overlay.height);
  if (settings.touch === 'off' || (settings.touch === 'auto' && !touchSeen)) return;
  for (const c of layout()) {
    const on = c.pad ? pressed & 15 : pressed & c.bit;
    octx.fillStyle = `rgba(255,255,255,${on ? 0.45 : 0.22})`;
    octx.beginPath();
    octx.arc(c.x, c.y, c.r, 0, Math.PI * 2);
    octx.fill();
  }
}

// Sound: started by a click or key (browsers allow it only then).
let sound = null;
async function startSound() {
  if (sound) return;
  const ctx = new AudioContext({ sampleRate: 48000 });
  await ctx.audioWorklet.addModule('audio-worklet.js');
  const node = new AudioWorkletNode(ctx, 'game-sound', { outputChannelCount: [2] });
  node.connect(ctx.destination);
  sound = node;
}
for (const ev of ['keydown', 'pointerdown', 'touchstart']) addEventListener(ev, startSound, { once: true });
document.getElementById('sound').onclick = startSound;

function toggleFull() {
  if (document.fullscreenElement) document.exitFullscreen(); else document.documentElement.requestFullscreen();
}
document.getElementById('full').onclick = toggleFull;
document.getElementById('back').onclick = () => { location.href = 'index.html'; };

// The loop.
const screen = document.getElementById('screen').getContext('2d');
const image = screen.createImageData(160, 144);
const previous = new Uint8Array(160 * 144 * 4);
const blended = new Uint8Array(160 * 144 * 4);
applySettings();
let last = performance.now();
let owed = 0;
// Saving: one write at a time; a save asked for meanwhile follows it.
let saving = false;
let again = false;
function keep() {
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
let lastTouched = 0;
function frame(now) {
  owed += now - last;
  last = now;
  if (owed > 250) owed = FRAME_MS; // the tab was away: carry on, not catch up
  const pad = gamepads();
  const touched = touchButtons();
  const pressed = keys | pad | touched;
  // Start and Select together on the on-screen pad open the settings (as F1 and the window's pad).
  const both = BITS.start | BITS.select;
  if ((touched & both) === both && (touched & ~lastTouched & both) && !dialog.open) showSettings();
  lastTouched = touched;
  if (!settings.fast_forward) fast = false;
  if (dialog.open) {
    // The game waits while the settings are open (and the count of frames starts again).
    owed = 0;
    fpsFrames = 0;
    fpsSince = performance.now();
    requestAnimationFrame(frame);
    return;
  }
  let runs = fast ? 8 : 0;
  while (!fast && owed >= FRAME_MS && runs < 3) {
    owed -= FRAME_MS;
    runs++;
  }
  countFps(runs);
  for (let i = 0; i < runs; i++) {
    rt.wl3_frame(pressed);
    if (sound && !fast) {
      const n = rt.wl3_audio_len();
      if (n > 0) {
        const p = rt.wl3_audio();
        const s = new Int16Array(rt.memory.buffer, p, n);
        const f = new Float32Array(n);
        const v = settings.volume / 100 / 32768;
        for (let j = 0; j < n; j++) f[j] = s[j] * v;
        sound.port.postMessage(f, [f.buffer]);
      }
    }
    rt.wl3_audio_clear();
  }
  if (runs > 0) {
    const pic = rt.wl3_picture();
    const now = new Uint8Array(rt.memory.buffer, pic, 160 * 144 * 4);
    if (settings.frame_blend) {
      // Each picture with the one before, half and half (as the window's frame_blend).
      for (let j = 0; j < now.length; j++) {
        const x = now[j];
        blended[j] = (x + previous[j]) >> 1;
        previous[j] = x;
      }
      image.data.set(blended);
    } else {
      previous.set(now);
      image.data.set(now);
    }
    screen.putImageData(image, 0, 0);
    if (rt.wl3_sram_dirty()) keep();
  }
  drawTouch(pressed);
  requestAnimationFrame(frame);
}
setTimeout(() => message(''), 6000);
requestAnimationFrame(frame);
