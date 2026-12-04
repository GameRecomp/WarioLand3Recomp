// SPDX-License-Identifier: MIT
// Smoothing tiles away from the frame (docs/PLAN.md, "Tiles as textures"): the player's own module
// (warioland3_web.wasm, without a game) in a web worker. A job's texture comes from the cache
// (IndexedDB, deflated) when kept there, else it is smoothed here (wl3_smooth); the player says
// which textures to keep ('store': shown in more than one frame).
let x = null;
let db = null;

const DB = 'warioland3-tiles';
const STORE = 'textures';

const openDb = () => new Promise((resolve) => {
  try {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE);
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => resolve(null);
  } catch {
    resolve(null);
  }
});

const request = (r) => new Promise((resolve) => {
  r.onsuccess = () => resolve(r.result);
  r.onerror = () => resolve(undefined);
});

const through = async (bytes, stream) =>
  new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(stream)).arrayBuffer());

const load = async (key, length) => {
  if (!db) return null;
  try {
    const packed = await request(db.transaction(STORE).objectStore(STORE).get(key));
    if (!packed) return null;
    const rgba = await through(packed, new DecompressionStream('deflate-raw'));
    return rgba.length === length ? rgba : null;
  } catch {
    return null;
  }
};

const keep = async (key, rgba) => {
  if (!db) return;
  try {
    const packed = await through(rgba, new CompressionStream('deflate-raw'));
    await request(db.transaction(STORE, 'readwrite').objectStore(STORE).put(packed, key));
  } catch {
    // Full, or not allowed (a private window): smoothing goes on without.
  }
};

const smooth = (job) => {
  const p = x.wl3_scratch(job.length);
  new Uint8Array(x.memory.buffer, p, job.length).set(job);
  const n = x.wl3_smooth(job.length);
  return new Uint8Array(x.memory.buffer, x.wl3_smoothed(), n).slice();
};

// Messages wait for the module: one may come before it is instantiated.
let ready = null;
self.onmessage = async (e) => {
  const m = e.data;
  if (m.op === 'init') {
    ready = (async () => {
      x = (await WebAssembly.instantiate(m.module, {})).exports;
      db = await openDb();
    })();
    return;
  }
  await ready;
  if (m.op === 'job') {
    // The factor is the job's byte 13: a texture 8 × factor a side.
    const side = 8 * m.job[13];
    const rgba = (await load(m.key, side * side * 4)) ?? smooth(m.job);
    self.postMessage({ ticket: m.ticket, rgba }, [rgba.buffer]);
  } else if (m.op === 'store') {
    await keep(m.key, m.rgba);
  }
};
