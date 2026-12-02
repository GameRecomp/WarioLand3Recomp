// SPDX-License-Identifier: MIT
// The converter page: the dump is identified and converted in a worker (rc-web); a package is
// offered as a download, or the game is stored in this browser (OPFS) and played on play.html.
const NAMES = {
  windows: 'Windows', 'windows-arm64': 'Windows (ARM64)', linux: 'Linux', 'linux-arm64': 'Linux (ARM64)',
  macos: 'macOS', android: 'Android', ios: 'iOS', web: 'Play in this browser',
};
const EXT = { linux: 'AppImage', 'linux-arm64': 'AppImage', android: 'apk', ios: 'ipa' };

const worker = new Worker(new URL('worker.js', import.meta.url), { type: 'module' });
let next = 1;
const waiting = new Map();
worker.onmessage = (e) => {
  const { id, ok, data, error } = e.data;
  const w = waiting.get(id);
  waiting.delete(id);
  if (ok) w.resolve(data); else w.reject(new Error(error));
};
const call = (op, args, transfer = []) => new Promise((resolve, reject) => {
  const id = next++;
  waiting.set(id, { resolve, reject });
  worker.postMessage({ id, op, ...args }, transfer);
});

const status = (t) => { document.getElementById('status').textContent = t; };
let rom = null;
const buttons = [];

document.getElementById('rom').addEventListener('change', async (e) => {
  const file = e.target.files[0];
  if (!file) return;
  const bytes = new Uint8Array(await file.arrayBuffer());
  const out = document.getElementById('romstatus');
  try {
    const name = await call('identify', { rom: bytes });
    rom = bytes;
    out.textContent = `✔ ${name}`;
    buttons.forEach((b) => { b.disabled = false; });
  } catch (err) {
    rom = null;
    out.textContent = `✘ ${err.message}`;
    buttons.forEach((b) => { b.disabled = true; });
  }
});

const download = (bytes, name) => {
  const url = URL.createObjectURL(new Blob([bytes]));
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
};

async function play() {
  status('Compiling the game for this browser…');
  const code = await call('wasm', { rom });
  const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3', { create: true });
  for (const [name, data] of [['rom.gbc', rom], ['code.wasm', code]]) {
    const w = await (await dir.getFileHandle(name, { create: true })).createWritable();
    await w.write(data);
    await w.close();
  }
  if (navigator.storage.persist) navigator.storage.persist();
  status('Stored in this browser.');
  location.href = 'play.html';
}

async function convert(system) {
  status(`Fetching the ${NAMES[system]} template…`);
  const res = await fetch(`templates/template-${system}.zip`);
  if (!res.ok) throw new Error(`no template for ${NAMES[system]} on this site yet`);
  const template = new Uint8Array(await res.arrayBuffer());
  status(`Compiling the game for ${NAMES[system]}…`);
  const pkg = await call('convert', { template, rom });
  download(pkg, `WarioLand3-${system}.${EXT[system] || 'zip'}`);
  status(`Done: WarioLand3-${system}.${EXT[system] || 'zip'}`);
}

const platforms = await (await fetch('platforms.json')).json();
const box = document.getElementById('systems');
for (const [system, on] of Object.entries(platforms)) {
  if (!on) continue;
  const b = document.createElement('button');
  b.textContent = NAMES[system] || system;
  if (system === 'web') b.classList.add('secondary');
  b.disabled = true;
  b.addEventListener('click', async () => {
    buttons.forEach((x) => { x.disabled = true; });
    try {
      if (system === 'web') await play(); else await convert(system);
    } catch (err) {
      status(`✘ ${err.message}`);
    }
    buttons.forEach((x) => { x.disabled = !rom; });
  });
  buttons.push(b);
  box.appendChild(b);
}
// A game stored before: play it straight away.
try {
  const dir = await (await navigator.storage.getDirectory()).getDirectoryHandle('warioland3');
  await dir.getFileHandle('code.wasm');
  const again = document.createElement('button');
  again.textContent = 'Continue the game stored here';
  again.classList.add('secondary');
  again.addEventListener('click', () => { location.href = 'play.html'; });
  box.appendChild(again);
} catch { /* nothing stored yet */ }
