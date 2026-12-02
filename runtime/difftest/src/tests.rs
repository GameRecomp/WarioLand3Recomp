// SPDX-License-Identifier: MIT
use super::*;
use rc_runtime::{interp, Machine, NoBattery};

/// xorshift64*: a fixed sequence, so a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

fn machine() -> Machine {
    Machine::new(
        ROM,
        0x2000,
        Box::new(rc_platform::null::Null::default()),
        Box::new(NoBattery),
    )
}

/// Puts the same random state into both machines.
fn randomize(m: &mut Machine, r: &mut Rng, at: u16) {
    let (c, x) = m.parts();
    c.a = r.byte();
    c.b = r.byte();
    c.c = r.byte();
    c.d = r.byte();
    c.e = r.byte();
    c.h = r.byte();
    c.l = r.byte();
    c.set_f(r.byte());
    c.sp = 0xc100 + (r.next() % 0x1e00) as u16;
    c.ime = (r.next() & 1) as u8;
    c.pc = at;
    c.cycles = 1000;
    c.deadline = u64::MAX;
    // WRAM and HRAM, through the bus's own writes (WRAM banks as mapped).
    for a in (0xc000u16..0xe000).step_by(1) {
        let v = r.byte();
        x.bus.write_slow(c, a, v);
    }
    for a in 0xff80u16..0xffff {
        let v = r.byte();
        x.bus.write_slow(c, a, v);
    }
    c.cycles = 1000;
    c.deadline = u64::MAX;
    // A call into code that is not lifted returns at once: one instruction is the test.
    x.stop = true;
}

fn snapshot(m: &mut Machine) -> (Vec<u64>, Vec<u8>) {
    let (c, x) = m.parts();
    let regs = vec![
        c.a.into(),
        c.b.into(),
        c.c.into(),
        c.d.into(),
        c.e.into(),
        c.h.into(),
        c.l.into(),
        c.f().into(),
        c.sp.into(),
        c.pc.into(),
        c.ime.into(),
        c.ime_delay.into(),
        c.cycles,
        c.deadline,
        c.rom_bank.into(),
    ];
    let mut mem = Vec::new();
    for a in 0xc000u16..0xe000 {
        mem.push(x.bus.peek(a));
    }
    for a in 0xff80u16..=0xffff {
        mem.push(x.bus.peek(a));
    }
    (regs, mem)
}

const NAMES: [&str; 15] = [
    "a",
    "b",
    "c",
    "d",
    "e",
    "h",
    "l",
    "f",
    "sp",
    "pc",
    "ime",
    "ime_delay",
    "cycles",
    "deadline",
    "rom_bank",
];

/// How a form is run besides the interpreter.
type Run = Box<dyn Fn(&mut Machine, u16)>;

#[test]
fn every_form_lifted_equals_interpreted() {
    let table: std::collections::HashMap<u16, rc_abi::LiftedFn> =
        ENTRIES.iter().map(|&(_, a, f)| (a, f)).collect();
    compare(Box::new(move |m, at| table[&at](&mut m.cpu, at)));
}

#[test]
fn every_form_native_equals_interpreted() {
    if NATIVE.is_empty() {
        return;
    }
    let loaded = rc_runtime::native::load(NATIVE).unwrap();
    let table: std::collections::HashMap<u16, rc_runtime::native::NativeFn> =
        loaded.entries.iter().map(|&(_, a, f)| (a, f)).collect();
    compare(Box::new(move |m, at| {
        let f = table[&at];
        // SAFETY: a function of the blob just loaded for this machine, given the CPU state of a
        // machine (helpers bound by Machine::new).
        unsafe { f(&mut *m.cpu, u32::from(at)) }
    }));
    drop(loaded);
}

fn compare(run: Run) {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let mut failures = Vec::new();
    for &(at, bytes) in FORMS {
        for round in 0..40 {
            let seed = r.next();
            let mut a = machine();
            let mut b = machine();
            randomize(&mut a, &mut Rng(seed), at);
            randomize(&mut b, &mut Rng(seed), at);
            {
                let (c, x) = a.parts();
                interp::step(c, &mut x.bus);
            }
            run(&mut b, at);
            let (ra, ma) = snapshot(&mut a);
            let (rb, mb) = snapshot(&mut b);
            if ra != rb || ma != mb {
                let regs: Vec<String> = (0..ra.len())
                    .filter(|&i| ra[i] != rb[i])
                    .map(|i| format!("{} interp {:#x} lifted {:#x}", NAMES[i], ra[i], rb[i]))
                    .collect();
                let mem = ma.iter().zip(&mb).filter(|(x, y)| x != y).count();
                failures.push(format!(
                    "{:02x?} round {round}: {}; {mem} memory bytes differ",
                    bytes,
                    regs.join(", ")
                ));
                break;
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} forms differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
