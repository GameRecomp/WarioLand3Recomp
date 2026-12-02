// SPDX-License-Identifier: MIT
//! The difftest in the browser's setting: this crate built for wasm32 holds the interpreter and
//! the forms' code module (`WASM`); `tools/difftest-wasm.mjs` puts the module's functions into
//! this module's table and, for every form and seed, has [`dt_prepare`] set the same random state
//! into two machines, steps one with the interpreter ([`dt_interp`]), calls the code module's
//! function on the other's CPU state ([`dt_cpu`]) and compares ([`dt_compare`]).

use crate::harness::*;
use rc_runtime::{interp, Machine};
use std::cell::RefCell;

thread_local! {
    static MACHINES: RefCell<Option<(Machine, Machine)>> = const { RefCell::new(None) };
}

#[no_mangle]
pub extern "C" fn dt_forms() -> *const u8 {
    crate::WASM.as_ptr()
}

#[no_mangle]
pub extern "C" fn dt_forms_len() -> usize {
    crate::WASM.len()
}

/// The forms' addresses: (address u16) pairs, `dt_count()` of them.
#[no_mangle]
pub extern "C" fn dt_count() -> usize {
    crate::FORMS.len()
}

#[no_mangle]
pub extern "C" fn dt_form(i: usize) -> u32 {
    u32::from(crate::FORMS[i].0)
}

/// The same random state for the form at `at` into both machines.
#[no_mangle]
pub extern "C" fn dt_prepare(seed: u64, at: u32) {
    let mut a = machine();
    let mut b = machine();
    randomize(&mut a, &mut Rng(seed), at as u16);
    randomize(&mut b, &mut Rng(seed), at as u16);
    MACHINES.with(|m| *m.borrow_mut() = Some((a, b)));
}

/// One interpreter step on the first machine.
#[no_mangle]
pub extern "C" fn dt_interp() {
    MACHINES.with(|m| {
        let mut m = m.borrow_mut();
        let (a, _) = m.as_mut().unwrap();
        let (c, x) = a.parts();
        interp::step(c, &mut x.bus);
    });
}

/// The second machine's CPU state, for the code module's function.
#[no_mangle]
pub extern "C" fn dt_cpu() -> *mut rc_abi::Cpu {
    MACHINES.with(|m| {
        let mut m = m.borrow_mut();
        let (_, b) = m.as_mut().unwrap();
        &mut *b.cpu as *mut rc_abi::Cpu
    })
}

/// 0 when both machines agree; else 1 + the index of the first register that differs (100 for
/// memory).
#[no_mangle]
pub extern "C" fn dt_compare() -> u32 {
    MACHINES.with(|m| {
        let mut m = m.borrow_mut();
        let (a, b) = m.as_mut().unwrap();
        let (ra, ma) = snapshot(a);
        let (rb, mb) = snapshot(b);
        if let Some(i) = (0..ra.len()).find(|&i| ra[i] != rb[i]) {
            return 1 + i as u32;
        }
        if ma != mb {
            return 100;
        }
        0
    })
}
