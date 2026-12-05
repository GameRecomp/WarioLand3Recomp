// SPDX-License-Identifier: MIT
// The page in a real browser: Firefox, headless, driven through geckodriver (WebDriver). Serves
// the site (tools/build-web) on localhost, picks a wrong file and then the dump on the converter
// page, converts for "Play in this browser", plays from the browser's storage with keys and fast
// forward until the game saves, reloads, and checks the save is still there and nothing failed.
//
//   tools/build-web build/site && node tools/test-web.mjs build/site "orig/Wario Land 3 (World) (En,Ja).gbc"
//
// Needs firefox and geckodriver on the PATH. Screenshots (RC_WEB_SHOTS=DIR) show the game: keep
// them on your machine. RC_WEB_SOUNDFONT=file.sf2: a SoundFont of yours added as "Add SoundFont"
// does and MUSIC INSTRUMENTS chosen (docs/PLAN.md M6d).
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

const [siteArg, romArg] = process.argv.slice(2);
if (!siteArg || !romArg) {
  console.error('usage: node tools/test-web.mjs SITE_DIR ROM');
  process.exit(2);
}
const site = path.resolve(siteArg);
const rom = path.resolve(romArg);
const shots = process.env.RC_WEB_SHOTS;
const soundFont = process.env.RC_WEB_SOUNDFONT && path.resolve(process.env.RC_WEB_SOUNDFONT);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const TYPES = {
  '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css',
  '.wasm': 'application/wasm', '.json': 'application/json', '.svg': 'image/svg+xml', '.zip': 'application/zip',
};
const server = http.createServer((req, res) => {
  const p = path.join(site, decodeURIComponent(new URL(req.url, 'http://x').pathname));
  if (!p.startsWith(site) || !fs.existsSync(p) || fs.statSync(p).isDirectory()) {
    res.writeHead(404).end();
    return;
  }
  res.writeHead(200, { 'Content-Type': TYPES[path.extname(p)] || 'application/octet-stream' });
  fs.createReadStream(p).pipe(res);
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;

const wdPort = 4400 + Math.floor(Math.random() * 500);
const gecko = spawn('geckodriver', ['--port', String(wdPort)], { stdio: 'ignore' });
const WD = `http://127.0.0.1:${wdPort}`;
const wd = async (method, p, body) => {
  const r = await fetch(WD + p, {
    method, headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body),
  });
  const v = (await r.json()).value;
  if (v && v.error) throw new Error(`${p}: ${v.error}: ${v.message}`);
  return v;
};
for (let i = 0; ; i++) {
  try {
    await fetch(`${WD}/status`);
    break;
  } catch {
    if (i > 50) throw new Error('geckodriver did not start');
    await sleep(100);
  }
}

const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? '✔' : '✘'} ${what}`);
  if (!ok) failures.push(what);
};

const { sessionId } = await wd('POST', '/session', {
  capabilities: { alwaysMatch: { browserName: 'firefox', 'moz:firefoxOptions': { args: ['-headless', '--width=900', '--height=800'] } } },
});
const S = `/session/${sessionId}`;
const js = (script) => wd('POST', `${S}/execute/sync`, { script, args: [] });
const jsAsync = (script) => wd('POST', `${S}/execute/async`, { script, args: [] });
const text = (id) => js(`return document.getElementById('${id}').textContent`);
const go = (url) => wd('POST', `${S}/url`, { url });
const until = async (cond, seconds) => {
  for (let i = 0; i < seconds * 4; i++) {
    const v = await cond();
    if (v) return v;
    await sleep(250);
  }
  return null;
};
const shot = async (name) => {
  if (shots) fs.writeFileSync(path.join(shots, name), Buffer.from(await wd('GET', `${S}/screenshot`), 'base64'));
};
const errors = () => js('return window.__errors || []');
const watchErrors = () => js(`window.__errors = [];
  addEventListener('error', (e) => __errors.push(String(e.message)));
  addEventListener('unhandledrejection', (e) => __errors.push(String(e.reason)));`);
// The JSON save's progress, as the page stored it (null: none yet).
const progress = () => jsAsync(`const done = arguments[0];
  (async () => {
    const d = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3', { create: true });
    const f = await (await d.getFileHandle('WarioLand3.json')).getFile();
    done(JSON.parse(await f.text()).progress);
  })().catch(() => done(null));`);
const stored = () => jsAsync(`const done = arguments[0];
  (async () => {
    const d = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3', { create: true });
    const out = {};
    for await (const [n, h] of d.entries()) if (h.kind === 'file') out[n] = (await h.getFile()).size;
    done(out);
  })().catch((e) => done(String(e)));`);
// The colours the picture shows (the WebGL canvas, read through a 2D one).
const colours = () => js(`const c = document.getElementById('screen');
  const d = document.createElement('canvas'); d.width = c.width; d.height = c.height;
  const x = d.getContext('2d'); x.drawImage(c, 0, 0);
  const p = x.getImageData(0, 0, d.width, d.height).data;
  const n = new Set(); for (let i = 0; i < p.length; i += 16) n.add(p[i] << 16 | p[i + 1] << 8 | p[i + 2]); return n.size;`);

try {
  // The converter page.
  await go(`${base}/index.html`);
  await watchErrors();
  const input = await wd('POST', `${S}/element`, { using: 'css selector', value: '#rom' });
  const pick = (file) => wd('POST', `${S}/element/${Object.values(input)[0]}/value`, { text: file });
  await pick(path.join(site, 'icon.svg'));
  check((await until(() => text('romstatus'), 30) || '').startsWith('✘'), 'a wrong file is refused');
  await pick(rom);
  const named = await until(async () => {
    const t = await text('romstatus');
    return t.startsWith('✔') && t;
  }, 60);
  check(!!named, `the dump is recognised (${named})`);
  const t0 = Date.now();
  await js("[...document.querySelectorAll('#systems button')].find((b) => b.textContent.startsWith('Play')).click()");
  const moved = await until(async () => (await js('return location.href')).includes('play.html'), 120);
  check(!!moved, `converted for the browser and stored (${((Date.now() - t0) / 1000).toFixed(1)} s)`);

  // The player, from the browser's storage.
  await watchErrors();
  const pictures = await until(async () => (await colours()) > 4, 20);
  check(!!pictures, 'the game draws');
  const files = await stored();
  check(files['rom.gbc'] > 0 && files['code.wasm'] > 0, `the dump and the code are stored (${JSON.stringify(files)})`);
  // Fast forward held, A / Start / Right in turn, until the game saves.
  const actions = [{ type: 'keyDown', value: '' }];
  for (let i = 0; i < 80; i++) {
    const k = ['x', '', ''][i % 3];
    actions.push({ type: 'keyDown', value: k }, { type: 'pause', duration: 200 }, { type: 'keyUp', value: k },
      { type: 'pause', duration: 300 });
  }
  actions.push({ type: 'keyUp', value: '' });
  await wd('POST', `${S}/actions`, { actions: [{ type: 'key', id: 'kb', actions }] });
  const saved = await until(progress, 10);
  check(!!saved, `the game saved into the browser's storage (WarioLand3.json, ${saved && saved.saves} saves)`);
  await shot('web-play.png');
  const fps = await jsAsync(`const done = arguments[0]; let n = 0; const t0 = performance.now();
    (function f() { n++; if (performance.now() - t0 < 2000) requestAnimationFrame(f); else done(n / 2); })();`);
  check(fps > 30, `the page keeps up (${fps} animation frames a second)`);
  const e1 = await errors();
  check(e1.length === 0, `no errors on the player page ${e1.length ? JSON.stringify(e1) : ''}`);

  // Again: the save is read back and the game runs.
  await go(`${base}/play.html`);
  await watchErrors();
  check(!!(await until(async () => (await colours()) > 4, 20)), 'after a reload the game runs again');
  check(JSON.stringify(await progress()) === JSON.stringify(saved), 'the save is still there');

  // The settings: the window's menu, from the bar's button and F1, worked with the keys.
  const key = (k) => wd('POST', `${S}/actions`, { actions: [{ type: 'key', id: 'kb', actions: [
    { type: 'keyDown', value: k }, { type: 'keyUp', value: k }, { type: 'pause', duration: 60 }] }] });
  const K = { up: '\uE013', down: '\uE015', left: '\uE012', right: '\uE014', enter: '\uE006', f1: '\uE031' };
  const menuOpen = () => js('return window.__player.menuOpen()');
  const settingsText = () => js('return window.__player.settings()');
  const scene = () => js('return window.__player.scene()');
  // A line of the browser's menu, by its place (shell.rs ITEMS), from the first.
  const LINE = { colours: 2, music: 7, rumble: 10, tiles: 11, pack: 13, view: 14, rewind: 18, fps: 19 };
  async function change(line, presses = 1) {
    await key(K.f1);
    for (let i = 0; i < line; i++) await key(K.down);
    for (let i = 0; i < presses; i++) await key(K.right);
    await key(K.f1);
  }
  await js("document.getElementById('settings-open').click()");
  check(await until(menuOpen, 5), 'the menu opens from the bar');
  // Once a picture with the menu is drawn.
  await sleep(300);
  const still = await colours();
  await sleep(600);
  check(await menuOpen() && (await colours()) === still, 'the game waits while it is open');
  await key(K.f1);
  check(!(await menuOpen()), 'F1 closes it');
  await change(LINE.colours);
  check((await settingsText()).includes('colors = lcd'), 'the menu changes the colours (LCD)');
  check((await settingsText()).includes('rumble = true'), 'rumble on by default');
  await change(LINE.rumble);
  check((await settingsText()).includes('rumble = false'), 'the menu turns rumble off');
  await change(LINE.rumble);
  check((await settingsText()).includes('rewind = false'), 'rewind off by default');
  await change(LINE.rewind);
  check((await settingsText()).includes('rewind = true'), 'the menu turns rewind on');
  // Held for a second (R), then on: the game goes back and runs on.
  await wd('POST', `${S}/actions`, { actions: [{ type: 'key', id: 'kb', actions: [
    { type: 'keyDown', value: 'r' }, { type: 'pause', duration: 1000 }, { type: 'keyUp', value: 'r' }] }] });
  check(!!(await until(async () => (await colours()) > 4, 10)), 'the game runs on after going back');
  await change(LINE.rewind);
  await change(LINE.fps);
  const shownFps = await until(async () => {
    const t = await js("const f = document.getElementById('fps'); return f.hidden ? '' : f.textContent");
    return /^\d+ FPS \d+ Hz$/.test(t) && Number(t.split(' ')[0]) > 30 && t;
  }, 10);
  check(!!shownFps, `the frames a second shown (${shownFps})`);
  // From the default (the window's shape) past the original to 16:9.
  await change(LINE.view, 2);
  const wide = await until(async () => {
    const sc = await scene();
    return Math.abs(sc[8] / sc[9] - 16 / 9) < 0.02 && sc;
  }, 10);
  check(!!wide, `the view 16:9 (${wide && `${Math.round(wide[8])} × ${Math.round(wide[9])}`})`);
  await change(LINE.tiles, 2);
  const tiled = await until(async () => {
    const sc = await scene();
    return sc[15] > 0 && sc;
  }, 10);
  check(!!tiled, `the tiles smoothed as textures (${tiled && tiled[15]} quads)`);
  // What the frames do not smooth in their own time the web workers do (or read from the cache).
  const workers = await until(async () => {
    const t = await js('return window.__player.tiles()');
    return t.workers > 0 && t.done > 0 && t;
  }, 20);
  check(!!workers, `tiles smoothed in web workers (${workers && JSON.stringify(workers)})`);
  await sleep(3000);
  const later = await js('return window.__player.tiles()');
  check(later.done > workers.done, `and on (three seconds later ${JSON.stringify(later)})`);
  await shot('web-wide-smooth.png');
  // Save and close: the line before the last.
  await key(K.f1);
  await key(K.up);
  await key(K.up);
  await key(K.enter);
  check(!(await menuOpen()), 'SAVE AND CLOSE closes it');
  await go(`${base}/play.html`);
  await watchErrors();
  await until(async () => (await colours()) > 4, 20);
  const kept = await settingsText();
  check(kept.includes('colors = lcd') && kept.includes('view = 16:9'), 'the settings are remembered');
  const e2 = await errors();
  check(e2.length === 0, `no errors with the settings ${e2.length ? JSON.stringify(e2) : ''}`);
  // A pack in the browser's storage (as "Add pack" keeps one): listed in the menu, chosen there.
  await jsAsync(`const done = arguments[0];
    (async () => {
      const d = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3');
      const p = await (await d.getDirectoryHandle('packs', { create: true })).getDirectoryHandle('test', { create: true });
      const w = await (await p.getFileHandle('glyphs.txt', { create: true })).createWritable();
      await w.write('# none\\n'); await w.close();
      done(true);
    })().catch((e) => done(String(e)));`);
  await go(`${base}/play.html`);
  await watchErrors();
  await until(async () => (await colours()) > 4, 20);
  await change(LINE.pack);
  const chosen = await settingsText();
  check(chosen.includes('pack = test'), 'a pack in the storage is chosen in the menu');
  // The sound button (a real click, as the browser wants one for sound): off, on, off; the bar
  // hidden after a few seconds without the mouse, shown again when it moves.
  const soundLabel = () => js("return document.getElementById('sound').textContent");
  const moveMouse = () => wd('POST', `${S}/actions`, { actions: [{ type: 'pointer', id: 'mouse', actions: [
    { type: 'pointerMove', x: 40, y: 40, duration: 0 }, { type: 'pointerMove', x: 80, y: 60, duration: 50 }] }] });
  const clickSound = async () => {
    await moveMouse();
    const el = await wd('POST', `${S}/element`, { using: 'css selector', value: '#sound' });
    await wd('POST', `${S}/element/${Object.values(el)[0]}/click`, {});
  };
  // (Keys have started it already, as a key or click does.)
  const before = await soundLabel();
  await clickSound();
  const flipped = before === 'Sound: on' ? 'Sound: off' : 'Sound: on';
  const once = await until(async () => (await soundLabel()) === flipped, 5);
  await clickSound();
  const back = await until(async () => (await soundLabel()) === before, 5);
  check(!!once && !!back, `the sound button turns the sound off and on (${before}, ${flipped}, ${before})`);
  const hidden = await until(() => js("return document.body.classList.contains('idle')"), 6);
  await moveMouse();
  const shown = await until(() => js("return !document.body.classList.contains('idle')"), 3);
  check(!!hidden && !!shown, 'the buttons hide when the mouse rests and come back when it moves');
  // A save from a file: a cartridge's raw .sav (an empty one) replaces the browser's, then the
  // JSON save kept before comes back the same way.
  const keptJson = await jsAsync(`const done = arguments[0];
    (async () => {
      const d = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3');
      done(await (await (await d.getFileHandle('WarioLand3.json')).getFile()).text());
    })().catch(() => done(null));`);
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'wl3-web-'));
  const blank = path.join(tmp, 'blank.sav');
  fs.writeFileSync(blank, Buffer.alloc(32768, 0xff));
  const backFile = path.join(tmp, 'WarioLand3.json');
  fs.writeFileSync(backFile, keptJson || '');
  async function importSave(file) {
    const el = await wd('POST', `${S}/element`, { using: 'css selector', value: '#save-input' });
    await js("document.getElementById('save-input').hidden = false");
    await wd('POST', `${S}/element/${Object.values(el)[0]}/value`, { text: file });
    await until(() => wd('GET', `${S}/alert/text`).then(() => true, () => false), 5);
    await wd('POST', `${S}/alert/accept`, {});
    await sleep(1500);
    await watchErrors();
    await until(async () => (await colours()) > 4, 20);
  }
  await importSave(blank);
  const emptied = await progress();
  check(JSON.stringify(emptied) !== JSON.stringify(keptJson && JSON.parse(keptJson).progress), 'a raw .sav is imported (the save replaced)');
  const was = keptJson && JSON.parse(keptJson).progress;
  await importSave(backFile);
  // (Compared with the keys sorted: the page writes them in its own order.)
  const same = (a, b) => {
    const sorted = (v) => (v && typeof v === 'object' && !Array.isArray(v)
      ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sorted(v[k])])) : v);
    return JSON.stringify(sorted(a)) === JSON.stringify(sorted(b));
  };
  check(!!was && same(await progress(), was), 'the exported JSON save comes back by import');
  const e3 = await errors();
  check(e3.length === 0, `no errors with the pack ${e3.length ? JSON.stringify(e3) : ''}`);
  if (soundFont) {
    // A SoundFont as "Add SoundFont" keeps it, then the music by its instruments.
    const el = await wd('POST', `${S}/element`, { using: 'css selector', value: '#soundfont-input' });
    await js("document.getElementById('soundfont-input').hidden = false");
    await wd('POST', `${S}/element/${Object.values(el)[0]}/value`, { text: soundFont });
    const added = await until(async () => {
      const t = await text('message');
      return t.startsWith('SoundFont') && t;
    }, 60);
    check(!!added, `a SoundFont is added (${added})`);
    await change(LINE.music);
    check((await settingsText()).includes('music = instruments'), 'the menu plays the music by instruments');
    await go(`${base}/play.html`);
    await watchErrors();
    check(!!(await until(async () => (await colours()) > 4, 30)), 'with the SoundFont kept the game runs again');
    await sleep(3000);
    const e4 = await errors();
    check(e4.length === 0, `no errors with the instruments ${e4.length ? JSON.stringify(e4) : ''}`);
  }
  await js("localStorage.removeItem('warioland3.cfg')");
  await go(`${base}/index.html`);
  const again = await until(() => js("return [...document.querySelectorAll('#systems button')].some((b) => b.textContent.startsWith('Continue'))"), 10);
  check(!!again, 'the converter page offers the stored game');
} finally {
  await wd('DELETE', S).catch(() => {});
  gecko.kill();
  server.close();
}
if (failures.length) {
  console.log(`${failures.length} failed`);
  process.exit(1);
}
console.log('the page works in Firefox');
