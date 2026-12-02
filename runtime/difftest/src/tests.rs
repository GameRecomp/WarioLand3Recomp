// SPDX-License-Identifier: MIT
use super::harness::*;
use super::*;
use rc_runtime::{interp, Machine};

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
