// SPDX-License-Identifier: MIT
//! The converter for the browser page: `rc-convert` built for `wasm32-unknown-unknown`, called by
//! `web/worker.js` through plain exports (no wasm-bindgen). The worker copies the dump and a
//! template in (`rcw_alloc`), calls one of the functions, and reads the result or the error.
//!
//! - `rcw_identify(rom)`: 1 when the dump is the one the converter knows.
//! - `rcw_wasm(rom)`: the browser player's code module.
//! - `rcw_convert(template, rom)`: a package for the template's system (native code, Cranelift).
//!
//! The result is at `rcw_result()` (`rcw_result_len()` bytes); on failure the functions return 0
//! and the message is the result.

use std::cell::RefCell;

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// `len` bytes for the worker to fill (never freed: a page converts a few times at most).
#[no_mangle]
pub extern "C" fn rcw_alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len];
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

fn bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    // SAFETY: the worker passes memory it got from `rcw_alloc` and filled, `len` bytes of it.
    unsafe { std::slice::from_raw_parts(p, len) }
}

fn finish(r: Result<Vec<u8>, String>) -> u32 {
    let (ok, data) = match r {
        Ok(v) => (1, v),
        Err(e) => (0, e.into_bytes()),
    };
    RESULT.with(|res| *res.borrow_mut() = data);
    ok
}

#[no_mangle]
pub extern "C" fn rcw_result() -> *const u8 {
    RESULT.with(|res| res.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn rcw_result_len() -> usize {
    RESULT.with(|res| res.borrow().len())
}

#[no_mangle]
pub extern "C" fn rcw_identify(rom: *const u8, len: usize) -> u32 {
    let rom = bytes(rom, len);
    finish(rc_convert::code::catalog().and_then(|c| {
        c.identify(rom)
            .map(|h| h.rom.name.clone().into_bytes())
            .ok_or_else(|| "unknown dump".into())
    }))
}

#[no_mangle]
pub extern "C" fn rcw_wasm(rom: *const u8, len: usize) -> u32 {
    let rom = bytes(rom, len);
    finish(rc_convert::code::catalog().and_then(|c| rc_convert::code::wasm(&c, rom)))
}

#[no_mangle]
pub extern "C" fn rcw_convert(
    tpl: *const u8,
    tpl_len: usize,
    rom: *const u8,
    rom_len: usize,
) -> u32 {
    let (tpl, rom) = (bytes(tpl, tpl_len), bytes(rom, rom_len));
    finish(rc_convert::code::catalog().and_then(|c| rc_convert::code::convert(&c, tpl, rom)))
}
