// SPDX-License-Identifier: MIT
// The page in a real browser: Firefox, headless, driven through geckodriver (WebDriver). Serves
// the site (tools/build-web) on localhost, picks a wrong file and then the dump on the converter
// page, converts for "Play in this browser", plays from the browser's storage with keys and fast
// forward until the game saves, reloads, and checks the save is still there and nothing failed.
//
//   tools/build-web build/site && node tools/test-web.mjs build/site "orig/Wario Land 3 (World) (En,Ja).gbc"
//
// Needs firefox and geckodriver on the PATH. Screenshots (RC_WEB_SHOTS=DIR) show the game: keep
// them on your machine.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';

const [siteArg, romArg] = process.argv.slice(2);
if (!siteArg || !romArg) {
  console.error('usage: node tools/test-web.mjs SITE_DIR ROM');
  process.exit(2);
}
const site = path.resolve(siteArg);
const rom = path.resolve(romArg);
const shots = process.env.RC_WEB_SHOTS;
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
    for await (const [n, h] of d.entries()) out[n] = (await h.getFile()).size;
    done(out);
  })().catch((e) => done(String(e)));`);
const colours = () => js(`const d = document.getElementById('screen').getContext('2d').getImageData(0, 0, 160, 144).data;
  const n = new Set(); for (let i = 0; i < d.length; i += 4) n.add(d[i] << 16 | d[i + 1] << 8 | d[i + 2]); return n.size;`);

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

  // The settings: from the bar's button and F1; the game waits; the colours change; remembered.
  const pictureHash = () => js(`const d = document.getElementById('screen').getContext('2d')
    .getImageData(0, 0, 160, 144).data; let h = 0; for (let i = 0; i < d.length; i++) h = (h * 31 + d[i]) | 0;
    return h;`);
  await js("document.getElementById('settings-open').click()");
  check(await js("return document.getElementById('settings').open"), 'the settings open from the bar');
  const still = await pictureHash();
  await new Promise((r) => setTimeout(r, 600));
  check((await pictureHash()) === still, 'the game waits while they are open');
  const rawColours = await js(`const d = document.getElementById('screen').getContext('2d')
    .getImageData(0, 0, 160, 144).data; return [d[0], d[1], d[2]].join(',');`);
  await js(`const s = document.querySelector('#settings select[name=colors]'); s.value = 'lcd';
    s.dispatchEvent(new Event('input', { bubbles: true }));`);
  await shot('web-settings.png');
  await wd('POST', `${S}/actions`, { actions: [{ type: 'key', id: 'kb', actions: [
    { type: 'keyDown', value: '\uE031' }, { type: 'keyUp', value: '\uE031' }] }] });
  check(!(await js("return document.getElementById('settings').open")), 'F1 closes them');
  const lcd = await until(async () => (await js(`const d = document.getElementById('screen').getContext('2d')
    .getImageData(0, 0, 160, 144).data; return [d[0], d[1], d[2]].join(',');`)) !== rawColours, 10);
  check(!!lcd, 'the LCD colours change the picture');
  await js(`const c = document.querySelector('#settings input[name=show_fps]'); c.checked = true;
    c.dispatchEvent(new Event('input', { bubbles: true }));`);
  const shownFps = await until(async () => {
    const t = await js("const f = document.getElementById('fps'); return f.hidden ? '' : f.textContent");
    return /^\d+ FPS$/.test(t) && Number(t.split(' ')[0]) > 30 && t;
  }, 10);
  check(!!shownFps, `the frames a second shown (${shownFps})`);
  await go(`${base}/play.html`);
  await until(async () => (await colours()) > 4, 20);
  const kept = await js(`return JSON.parse(localStorage.getItem('warioland3.settings') || '{}').colors`);
  check(kept === 'lcd', `the settings are remembered (${kept})`);
  await js("localStorage.removeItem('warioland3.settings')");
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
