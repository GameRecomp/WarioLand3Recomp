// SPDX-License-Identifier: MIT
// The converter in a worker: rc-web's WebAssembly module (Cranelift and the WebAssembly back end
// built for the browser), called through its plain exports.
// The handler is set at once and waits for the module: a message may arrive before it is loaded.
const ready = WebAssembly.instantiateStreaming(fetch(new URL('rc_web.wasm', import.meta.url)), {});
let x;

const copyIn = (bytes) => {
  const p = x.rcw_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
  return p;
};
const result = () => new Uint8Array(x.memory.buffer, x.rcw_result(), x.rcw_result_len()).slice();

self.onmessage = async (e) => {
  const { id, op, rom, template } = e.data;
  try {
    x ??= (await ready).instance.exports;
    let ok;
    if (op === 'identify') ok = x.rcw_identify(copyIn(rom), rom.length);
    else if (op === 'wasm') ok = x.rcw_wasm(copyIn(rom), rom.length);
    else if (op === 'convert') ok = x.rcw_convert(copyIn(template), template.length, copyIn(rom), rom.length);
    else throw new Error(`unknown operation ${op}`);
    const data = result();
    if (ok) {
      self.postMessage({ id, ok: true, data: op === 'identify' ? new TextDecoder().decode(data) : data },
        op === 'identify' ? [] : [data.buffer]);
    } else {
      self.postMessage({ id, ok: false, error: new TextDecoder().decode(data) });
    }
  } catch (err) {
    self.postMessage({ id, ok: false, error: String(err) });
  }
};
