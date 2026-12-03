// SPDX-License-Identifier: MIT
// The browser player without a browser: the player module and the game's code module run in
// Node, frames are played with recorded input, and their pictures hashed as the native program
// hashes them (RC_FRAMEHASH), so the two can be compared.
//
//   node tools/play-node.mjs ROM CODE.wasm FRAMES [INPUT_FILE] [HASHES_OUT]
//
// CODE.wasm: `recomp wasm`, or "-" to run the interpreter. INPUT_FILE: as RC_RECORD writes it,
// or "-" for none (the attract demo).
import fs from 'node:fs';

const [romPath, codePath, framesArg, inputPath, hashesOut] = process.argv.slice(2);
const frames = Number(framesArg || 600);
const player = await WebAssembly.instantiate(
  fs.readFileSync(new URL('../target/wasm32-unknown-unknown/release/warioland3_web.wasm', import.meta.url)),
  {},
);
const rt = player.instance.exports;
const copyIn = (bytes) => {
  const p = rt.wl3_alloc(bytes.length);
  new Uint8Array(rt.memory.buffer, p, bytes.length).set(bytes);
  return p;
};
const rom = fs.readFileSync(romPath);
if (rt.wl3_init(copyIn(rom), rom.length, 0, 0) !== 0) throw new Error('wl3_init failed');

if (codePath && codePath !== '-') {
  const code = await WebAssembly.compile(fs.readFileSync(codePath));
  const entries = new Uint8Array(WebAssembly.Module.customSections(code, 'rc.entries')[0]);
  const funcs = new Set();
  for (let i = 0; i < entries.length; i += 8) funcs.add(new DataView(entries.buffer).getUint32(i + 4, true));
  const table = rt.__indirect_function_table;
  const base = table.length;
  table.grow(Math.max(...funcs) + 1);
  await WebAssembly.instantiate(code, {
    env: { memory: rt.memory, table, table_base: new WebAssembly.Global({ value: 'i32' }, base) },
    rc: {
      exec: rt.rc_h_exec, service: rt.rc_h_service, call: rt.rc_h_call, halt: rt.rc_h_halt,
      push16: rt.rc_h_push16, pop16: rt.rc_h_pop16, illegal: rt.rc_h_illegal,
      read_slow: rt.rc_h_read_slow, write_slow: rt.rc_h_write_slow, cb_shift: rt.rc_h_cb_shift,
    },
  });
  rt.wl3_register(copyIn(entries), entries.length / 8, base);
}

// Input as RC_RECORD writes it: frame:buttons:frames, ...
const BITS = { r: 1, l: 2, u: 4, d: 8, a: 16, b: 32, s: 64, t: 128 };
const held = new Uint8Array(frames + 2);
if (inputPath && inputPath !== '-') {
  for (const e of fs.readFileSync(inputPath, 'utf8').trim().split(',').filter(Boolean)) {
    const [at, names, len] = e.split(':');
    let b = 0;
    for (const c of names) b |= BITS[c] || 0;
    for (let f = Number(at); f < Number(at) + Number(len) && f < held.length; f++) held[f] |= b;
  }
}

// FNV-1a over the 0x00RRGGBB pixels, as rc_runtime::machine::picture_hash.
const hash = (rgba) => {
  let h = 0xcbf29ce484222325n;
  for (let i = 0; i < rgba.length; i += 4) {
    const p = BigInt((rgba[i] << 16) | (rgba[i + 1] << 8) | rgba[i + 2]);
    h = ((h ^ p) * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return h.toString(16).padStart(16, '0');
};

const started = process.hrtime.bigint();
const hashes = [];
for (let f = 1; f <= frames; f++) {
  // The buttons the host reports at the end of frame f (as natively).
  rt.wl3_frame(held[f]);
  const pic = rt.wl3_picture();
  const rgba = new Uint8Array(rt.memory.buffer, pic, 160 * 144 * 4);
  if (hashesOut) hashes.push(hash(rgba));
  rt.wl3_audio_clear();
}
const secs = Number(process.hrtime.bigint() - started) / 1e9;
console.log(`${frames} frames in ${secs.toFixed(2)} s (${(frames / secs).toFixed(0)} frames a second)`);
if (hashesOut) fs.writeFileSync(hashesOut, hashes.join('\n') + '\n');
