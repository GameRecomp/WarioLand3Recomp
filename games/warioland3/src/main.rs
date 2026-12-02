// SPDX-License-Identifier: MIT
//! `warioland3`: the program (the work is in the library, which Android loads as `libmain.so`).

fn main() -> std::process::ExitCode {
    warioland3::main()
}
