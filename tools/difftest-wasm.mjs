// SPDX-License-Identifier: MIT
// The difftest for the WebAssembly code module (rc-emit-wasm): every SM83 instruction form, from
// the same random states, run by the interpreter and by the code module's function, in Node, as
// the browser runs them (runtime/difftest built for wasm32 holds the interpreter, the machines and
// the forms' code module).
//
//   cargo build --release --target wasm32-unknown-unknown -p rc-difftest
//   node tools/difftest-wasm.mjs
import fs from 'node:fs';

// As runtime/difftest/src/harness.rs's NAMES.
const NAMES = ['a', 'b', 'c', 'd', 'e', 'h', 'l', 'f', 'sp', 'pc', 'ime', 'ime_delay', 'cycles', 'deadline',
  'rom_bank'];
const path = new URL('../target/wasm32-unknown-unknown/release/rc_difftest.wasm', import.meta.url);
const dt = (await WebAssembly.instantiate(fs.readFileSync(path), {})).instance.exports;

const code = await WebAssembly.compile(new Uint8Array(dt.memory.buffer, dt.dt_forms(), dt.dt_forms_len()).slice());
const entries = new DataView(WebAssembly.Module.customSections(code, 'rc.entries')[0]);
const table = dt.__indirect_function_table;
const base = table.length;
let count = 0;
for (let i = 0; i < entries.byteLength; i += 8) count = Math.max(count, entries.getUint32(i + 4, true) + 1);
table.grow(count);
await WebAssembly.instantiate(code, {
  env: { memory: dt.memory, table, table_base: new WebAssembly.Global({ value: 'i32' }, base) },
  rc: {
    exec: dt.rc_h_exec, service: dt.rc_h_service, call: dt.rc_h_call, halt: dt.rc_h_halt,
    push16: dt.rc_h_push16, pop16: dt.rc_h_pop16, illegal: dt.rc_h_illegal,
    read_slow: dt.rc_h_read_slow, write_slow: dt.rc_h_write_slow, cb_shift: dt.rc_h_cb_shift,
  },
});
const fn = new Map();
for (let i = 0; i < entries.byteLength; i += 8) {
  fn.set(entries.getUint32(i, true) & 0xffff, table.get(base + entries.getUint32(i + 4, true)));
}

// xorshift64*, as the native difftest's seeds.
let state = 0x9e3779b97f4a7c15n;
const next = () => {
  state ^= state >> 12n;
  state ^= (state << 25n) & 0xffffffffffffffffn;
  state ^= state >> 27n;
  return (state * 0x2545f4914f6cdd1dn) & 0xffffffffffffffffn;
};

const failures = [];
const forms = dt.dt_count();
for (let i = 0; i < forms; i++) {
  const at = dt.dt_form(i);
  const f = fn.get(at);
  if (!f) {
    failures.push(`${at.toString(16)}: no function in the code module`);
    continue;
  }
  for (let round = 0; round < 40; round++) {
    dt.dt_prepare(next(), at);
    dt.dt_interp();
    f(dt.dt_cpu(), at);
    const d = dt.dt_compare();
    if (d) {
      failures.push(`${at.toString(16)} round ${round}: ${d === 100 ? 'memory' : NAMES[d - 1] ?? `register ${d - 1}`} differs`);
      break;
    }
  }
}
if (failures.length) {
  console.log(`${failures.length} of ${forms} forms differ:\n${failures.join('\n')}`);
  process.exit(1);
}
console.log(`${forms} forms × 40 states: the code module equals the interpreter`);
