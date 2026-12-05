// SPDX-License-Identifier: MIT
//! Running lifted code: the dispatcher, the entry points generated code calls
//! (`rc_abi::ops`), and the interpreter as the fallback for everything not lifted.
//!
//! Lifted code calls its callees as host functions and checks, after each, that the guest
//! returned to the call's continuation; any other transfer (a jump into another function, `jp hl`,
//! a bank only known at run time, a return elsewhere, stopping) sets `pc` and returns. The
//! dispatcher ([`run_call`]) then continues at `pc`: a lifted block if there is one, else the
//! interpreter, instruction by instruction, until it reaches lifted code again. So the guest's own
//! stack decides where execution goes, and the host stack only ever holds what is still valid.

use crate::machine::{service, Ctx, Machine};
use crate::{interp, trace};
use rc_abi::{Cpu, LiftedFn};
use std::collections::HashMap;
use std::sync::OnceLock;

/// A block start's function: lifted Rust built into the program, or native code a package
/// carries (the converter's, `native`).
#[derive(Clone, Copy)]
pub enum Entry {
    Rust(LiftedFn),
    Native(crate::native::NativeFn),
}

/// The lifted code's block starts: (bank, address) to the function that contains it.
static TABLE: OnceLock<HashMap<(u16, u16), Entry>> = OnceLock::new();

/// Registers the generated table (once, before running).
pub fn register(entries: &[(u16, u16, LiftedFn)]) {
    let map = entries
        .iter()
        .map(|&(b, a, f)| ((b, a), Entry::Rust(f)))
        .collect();
    let _ = TABLE.set(map);
}

/// Registers the browser's code module: function `i` is table slot `table_base + i`
/// (`rc-emit-wasm`'s entries: bank << 16 | address, function index).
#[cfg(target_family = "wasm")]
pub fn register_wasm(entries: &[(u32, u32)], table_base: u32) {
    let map = entries
        .iter()
        .map(|&(key, i)| {
            // SAFETY: on wasm32 a function pointer is a table slot; the page put the code
            // module's function `i`, of this signature, at `table_base + i`.
            let f: crate::native::NativeFn =
                unsafe { std::mem::transmute((table_base + i) as usize) };
            (((key >> 16) as u16, key as u16), Entry::Native(f))
        })
        .collect();
    let _ = TABLE.set(map);
}

/// Registers a package's native code (once, before running); it stays loaded for good.
pub fn register_native(loaded: crate::native::Loaded) {
    let map = loaded
        .entries
        .iter()
        .map(|&(b, a, f)| ((b, a), Entry::Native(f)))
        .collect();
    let _ = TABLE.set(map);
    // The executable memory lives as long as the program.
    std::mem::forget(loaded);
}

/// Whether lifted code was registered.
pub fn available() -> bool {
    TABLE.get().is_some_and(|t| !t.is_empty())
}

fn lookup(c: &Cpu, pc: u16) -> Option<Entry> {
    let key = match pc {
        0x0000..=0x3fff => (0, pc),
        0x4000..=0x7fff => (c.rom_bank, pc),
        _ => return None,
    };
    TABLE.get()?.get(&key).copied()
}

/// The context behind a CPU state. Borrowed briefly, never across a call into lifted code.
fn ctx<'a>(c: &Cpu) -> &'a mut Ctx {
    // SAFETY: `Machine::new` points `ctx` at its context, which outlives every run; callers keep
    // the borrow short and never hold it while lifted code (which takes its own) runs.
    unsafe { &mut *c.ctx.cast::<Ctx>() }
}

/// Runs the guest from `pc` until the code returns with the stack pointer at `stop_sp` or above
/// (the frame that was called is gone), or the machine stops. `stop_sp` above 0xFFFF: never.
pub fn run_call(c: &mut Cpu, stop_sp: u32) {
    loop {
        if ctx(c).stop {
            return;
        }
        let bus = &ctx(c).bus;
        if !bus.halt_bug && !bus.halted {
            if let Some(e) = lookup(c, c.pc) {
                ctx(c).entries += 1;
                match e {
                    Entry::Rust(f) => f(c, c.pc),
                    Entry::Native(f) => {
                        let pc = u32::from(c.pc);
                        // SAFETY: a function of the loaded blob, made for this machine and the
                        // CPU layout (checked when loading); it gets the CPU state it runs on.
                        unsafe { f(c, pc) }
                    }
                }
                if u32::from(c.sp) >= stop_sp {
                    return;
                }
                continue;
            }
        }
        // Not lifted: one instruction on the interpreter, with the boundary service first.
        if c.cycles >= c.deadline {
            service(c, ctx(c));
            continue;
        }
        if interp::skip_countdown(c, &ctx(c).bus) {
            *ctx(c).misses.entry((0, c.pc.wrapping_sub(3))).or_default() += 1;
            continue;
        }
        let op = ctx(c).bus.peek(c.pc);
        let returning = trace::kind(op) == trace::Kind::Return;
        let at = trace::loc(c, &ctx(c).bus, c.pc);
        *ctx(c).misses.entry(at).or_default() += 1;
        interp::step(c, &mut ctx(c).bus);
        if returning && u32::from(c.sp) >= stop_sp {
            return;
        }
    }
}

// ---- the entry points of rc_abi::ops ----

#[no_mangle]
pub fn rc_read_slow(c: &mut Cpu, a: u16) -> u8 {
    ctx(c).bus.read_slow(c, a)
}

#[no_mangle]
pub fn rc_write_slow(c: &mut Cpu, a: u16, v: u8) {
    ctx(c).bus.write_slow(c, a, v)
}

#[no_mangle]
pub fn rc_service(c: &mut Cpu, at: u16) -> bool {
    loop {
        c.pc = at;
        let entered = service(c, ctx(c));
        if ctx(c).stop {
            return false;
        }
        if !entered {
            return true;
        }
        // The handler runs until its `reti` (the return address `at` was pushed).
        run_call(c, u32::from(c.sp) + 2);
        if ctx(c).stop || c.pc != at {
            return false;
        }
        if c.cycles < c.deadline {
            return true;
        }
    }
}

#[no_mangle]
pub fn rc_call(c: &mut Cpu, target: u16) {
    c.pc = target;
    run_call(c, u32::from(c.sp) + 2);
}

#[no_mangle]
pub fn rc_halt(c: &mut Cpu, next: u16) -> bool {
    let pending = |c: &Cpu| {
        let b = &ctx(c).bus;
        b.ie & b.iflag & 0x1f != 0
    };
    if c.ime == 0 && pending(c) {
        // The halt bug: the next opcode is read twice. The interpreter does that.
        ctx(c).bus.halt_bug = true;
        c.pc = next;
        return false;
    }
    ctx(c).bus.halted = true;
    loop {
        if c.cycles >= c.deadline && !rc_service(c, next) {
            return false;
        }
        if !ctx(c).bus.halted {
            // An interrupt was taken and its handler returned here.
            return true;
        }
        if pending(c) {
            ctx(c).bus.halted = false;
            c.cycles += 1;
            return true;
        }
        c.cycles = c.cycles.max(c.deadline);
    }
}

#[no_mangle]
pub fn rc_stop(c: &mut Cpu) {
    ctx(c).bus.stop(c);
}

#[no_mangle]
pub fn rc_illegal(c: &mut Cpu, at: u16, op: u8) {
    panic!(
        "illegal opcode {op:#04x} at {at:#06x} (bank {:#x})",
        c.rom_bank
    );
}

impl Machine {
    /// Runs the lifted program (with the interpreter where nothing is lifted) until `frames` more
    /// frames were shown or the host asks to stop.
    pub fn run_lifted_for(&mut self, frames: u64) {
        let c: &mut Cpu = &mut self.cpu;
        let x = ctx(c);
        x.stop = x.quit;
        x.frame_limit = x.frames.saturating_add(frames);
        loop {
            while !ctx(c).stop {
                run_call(c, u32::MAX);
            }
            if !crate::machine::rewound(c, ctx(c)) {
                break;
            }
        }
    }
}
