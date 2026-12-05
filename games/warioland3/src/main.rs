// SPDX-License-Identifier: MIT
//! `warioland3`: the program (the work is in the library, which Android loads as `libmain.so`).
//!
//! On Windows a windowed program: started from Explorer, no console window opens; started from a
//! console, it writes to that console ([`console::attach`]).

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    console::attach();
    warioland3::main()
}

#[cfg(windows)]
mod console {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const STD_ERROR_HANDLE: u32 = -12i32 as u32;
    const GENERIC_READ_WRITE: u32 = 0xc000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 3;
    const OPEN_EXISTING: u32 = 3;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process: u32) -> i32;
        fn GetStdHandle(which: u32) -> Handle;
        fn SetStdHandle(which: u32, handle: Handle) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
    }

    fn missing(h: Handle) -> bool {
        h.is_null() || h as isize == -1
    }

    /// Writes to the console the program was started from, if any. Output already sent elsewhere
    /// (a pipe or a file) stays there.
    pub fn attach() {
        // SAFETY: plain Win32 calls with valid arguments; the handles are the process's own.
        unsafe {
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            let err = GetStdHandle(STD_ERROR_HANDLE);
            if !(missing(out) && missing(err)) || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
                return;
            }
            let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
            for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                if !missing(GetStdHandle(which)) {
                    continue;
                }
                let h = CreateFileW(
                    name.as_ptr(),
                    GENERIC_READ_WRITE,
                    FILE_SHARE_READ_WRITE,
                    std::ptr::null_mut(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                );
                if !missing(h) {
                    SetStdHandle(which, h);
                }
            }
        }
    }
}
