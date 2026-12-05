// SPDX-License-Identifier: MIT
//! Native code from the converter (`rc-emit-native`, Cranelift): the helpers it calls, the code
//! blob loaded into executable memory, and its entries in the dispatcher.
//!
//! Native functions are `extern "C" fn(*mut Cpu, u32)` (the CPU state, the block to start at).
//! They do control flow, cycles and the deadline check themselves and reach the runtime through
//! the table at `Cpu::helpers` (the numbers in [`helper`]); an instruction's work besides control
//! flow is [`exec`], the same operations lifted Rust calls (`rc_abi::ops`), held to the
//! interpreter by the difftests.
//!
//! The blob (all numbers little-endian u32):
//!
//! ```text
//! 0   "RCSM83NB"
//! 8   format (1)
//! 12  target id (rc-emit-native's Target::id)
//! 16  offset of Cpu::helpers
//! 20  function count F
//! 24  block count B
//! 28  offset of the code from the start of the blob (64-aligned)
//! 32  code size
//! 36  functions: F × (bank << 16 | address, offset in the code)
//!     blocks: B × (bank << 16 | address, function index)
//!     zeros up to the code, then the code
//! ```

use rc_abi::ops::{self, *};
use rc_abi::Cpu;
use rc_sm83::{Ind, Op, R16, R8};

pub const MAGIC: &[u8; 8] = b"RCSM83NB";
pub const FORMAT: u32 = 1;

/// A native function.
pub type NativeFn = unsafe extern "C" fn(*mut Cpu, u32);

/// The helper numbers (the table's order), shared with `rc-emit-native`.
pub mod helper {
    pub const EXEC: usize = 0;
    pub const SERVICE: usize = 1;
    pub const CALL: usize = 2;
    pub const HALT: usize = 3;
    pub const PUSH16: usize = 4;
    pub const POP16: usize = 5;
    pub const ILLEGAL: usize = 6;
    pub const READ_SLOW: usize = 7;
    pub const WRITE_SLOW: usize = 8;
    pub const ALU: usize = 9;
    pub const CB_SHIFT: usize = 10;
    pub const COUNT: usize = 11;
}

fn cpu<'a>(c: *mut Cpu) -> &'a mut Cpu {
    // SAFETY: native code calls the helpers with the CPU state it was given, valid and not
    // otherwise borrowed while the call runs.
    unsafe { &mut *c }
}

unsafe extern "C" fn h_exec(c: *mut Cpu, at: u32, bytes: u32) {
    exec(cpu(c), at as u16, bytes.to_le_bytes());
}

unsafe extern "C" fn h_service(c: *mut Cpu, at: u32) -> u32 {
    u32::from(rc_service(cpu(c), at as u16))
}

unsafe extern "C" fn h_call(c: *mut Cpu, target: u32) {
    rc_call(cpu(c), target as u16);
}

unsafe extern "C" fn h_halt(c: *mut Cpu, next: u32) -> u32 {
    u32::from(rc_halt(cpu(c), next as u16))
}

unsafe extern "C" fn h_push16(c: *mut Cpu, v: u32) {
    push16(cpu(c), v as u16);
}

unsafe extern "C" fn h_pop16(c: *mut Cpu) -> u32 {
    u32::from(pop16(cpu(c)))
}

unsafe extern "C" fn h_illegal(c: *mut Cpu, at: u32, op: u32) {
    rc_illegal(cpu(c), at as u16, op as u8);
}

unsafe extern "C" fn h_read_slow(c: *mut Cpu, a: u32) -> u32 {
    let c = cpu(c);
    u32::from(crate::lifted::rc_read_slow(c, a as u16))
}

unsafe extern "C" fn h_write_slow(c: *mut Cpu, a: u32, v: u32) {
    let c = cpu(c);
    crate::lifted::rc_write_slow(c, a as u16, v as u8);
}

unsafe extern "C" fn h_alu(c: *mut Cpu, op: u32, v: u32) {
    alu(cpu(c), op as u8, v as u8);
}

unsafe extern "C" fn h_cb_shift(c: *mut Cpu, op: u32, v: u32) -> u32 {
    u32::from(cb_shift(cpu(c), op as u8, v as u8))
}

static HELPERS: std::sync::OnceLock<[usize; helper::COUNT]> = std::sync::OnceLock::new();

/// Points the CPU state at the helper table (before running native code).
pub fn bind(c: &mut Cpu) {
    let table = HELPERS.get_or_init(|| {
        [
            h_exec as *const () as usize,
            h_service as *const () as usize,
            h_call as *const () as usize,
            h_halt as *const () as usize,
            h_push16 as *const () as usize,
            h_pop16 as *const () as usize,
            h_illegal as *const () as usize,
            h_read_slow as *const () as usize,
            h_write_slow as *const () as usize,
            h_alu as *const () as usize,
            h_cb_shift as *const () as usize,
        ]
    });
    c.helpers = table.as_ptr();
}

/// The target id this machine runs (rc-emit-native's numbering).
pub fn host_target() -> u32 {
    if cfg!(all(target_arch = "x86_64", windows)) {
        2
    } else if cfg!(target_arch = "x86_64") {
        1
    } else if cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
        3
    } else if cfg!(all(target_arch = "aarch64", windows)) {
        6
    } else if cfg!(target_arch = "aarch64") {
        4
    } else {
        0
    }
}

/// The name of this machine's target, as packages name their code (`code-<name>.bin`).
pub fn target_name() -> Option<&'static str> {
    match host_target() {
        1 => Some("x86_64-sysv"),
        2 => Some("x86_64-windows"),
        3 => Some("arm64-apple"),
        4 => Some("arm64-linux"),
        6 => Some("arm64-windows"),
        _ => None,
    }
}

fn r8(c: &mut Cpu, r: R8) -> u8 {
    match r {
        R8::B => c.b,
        R8::C => c.c,
        R8::D => c.d,
        R8::E => c.e,
        R8::H => c.h,
        R8::L => c.l,
        R8::A => c.a,
        R8::Mhl => {
            let a = hl(c);
            rd(c, a)
        }
    }
}

fn set_r8(c: &mut Cpu, r: R8, v: u8) {
    match r {
        R8::B => c.b = v,
        R8::C => c.c = v,
        R8::D => c.d = v,
        R8::E => c.e = v,
        R8::H => c.h = v,
        R8::L => c.l = v,
        R8::A => c.a = v,
        R8::Mhl => {
            let a = hl(c);
            wr(c, a, v)
        }
    }
}

fn r16(c: &Cpu, r: R16) -> u16 {
    match r {
        R16::BC => bc(c),
        R16::DE => de(c),
        R16::HL => hl(c),
        R16::SP => c.sp,
        R16::AF => u16::from_be_bytes([c.a, c.f()]),
    }
}

fn set_r16(c: &mut Cpu, r: R16, v: u16) {
    match r {
        R16::BC => set_bc(c, v),
        R16::DE => set_de(c, v),
        R16::HL => set_hl(c, v),
        R16::SP => c.sp = v,
        R16::AF => {
            c.a = (v >> 8) as u8;
            c.set_f(v as u8);
        }
    }
}

fn ind_addr(c: &mut Cpu, ind: Ind) -> (u16, i8) {
    match ind {
        Ind::BC => (bc(c), 0),
        Ind::DE => (de(c), 0),
        Ind::HLInc => (hl(c), 1),
        Ind::HLDec => (hl(c), -1),
        Ind::Abs(nn) => (nn, 0),
        Ind::High(n) => (0xff00 | u16::from(n), 0),
        Ind::HighC => (0xff00 | u16::from(c.c), 0),
    }
}

/// One instruction's work besides control flow, as lifted Rust does it: its fetch cycles, then
/// its operation. Control flow (jumps, calls, returns, `halt`) is the native code's own.
pub fn exec(c: &mut Cpu, at: u16, bytes: [u8; 4]) {
    let insn = rc_sm83::decode(at, &bytes[..3]);
    c.cycles += u64::from(insn.len);
    match insn.op {
        Op::Nop => {}
        Op::Stop => rc_stop(c),
        Op::Di => {
            c.ime = 0;
            c.ime_delay = 0;
        }
        Op::Ei => {
            c.ime_delay = 1;
            c.deadline = 0;
        }
        Op::Ld(d, s) => {
            let v = r8(c, s);
            set_r8(c, d, v);
        }
        Op::LdImm(d, n) => set_r8(c, d, n),
        Op::LdImm16(r, n) => set_r16(c, r, n),
        Op::LoadA(ind) => {
            let (a, step) = ind_addr(c, ind);
            c.a = rd(c, a);
            if step != 0 {
                set_hl(c, a.wrapping_add(step as u16));
            }
        }
        Op::StoreA(ind) => {
            let (a, step) = ind_addr(c, ind);
            let v = c.a;
            wr(c, a, v);
            if step != 0 {
                set_hl(c, a.wrapping_add(step as u16));
            }
        }
        Op::StoreSp(nn) => {
            let [lo, hi] = c.sp.to_le_bytes();
            wr(c, nn, lo);
            wr(c, nn.wrapping_add(1), hi);
        }
        Op::LdSpHl => {
            c.cycles += 1;
            c.sp = hl(c);
        }
        Op::LdHlSpE(e) => {
            c.cycles += 1;
            let v = sp_plus(c, e as u8);
            set_hl(c, v);
        }
        Op::AddSpE(e) => {
            c.cycles += 2;
            c.sp = sp_plus(c, e as u8);
        }
        Op::Push(r) => {
            c.cycles += 1;
            let v = r16(c, r);
            push16(c, v);
        }
        Op::Pop(r) => {
            let v = pop16(c);
            set_r16(c, r, v);
        }
        Op::Inc(r) => {
            let v = r8(c, r);
            let v = inc8(c, v);
            set_r8(c, r, v);
        }
        Op::Dec(r) => {
            let v = r8(c, r);
            let v = dec8(c, v);
            set_r8(c, r, v);
        }
        Op::Inc16(r) => {
            c.cycles += 1;
            let v = r16(c, r).wrapping_add(1);
            set_r16(c, r, v);
        }
        Op::Dec16(r) => {
            c.cycles += 1;
            let v = r16(c, r).wrapping_sub(1);
            set_r16(c, r, v);
        }
        Op::AddHl(r) => {
            c.cycles += 1;
            let v = r16(c, r);
            add_hl(c, v);
        }
        Op::Alu(op, r) => {
            let v = r8(c, r);
            alu(c, op as u8, v);
        }
        Op::AluImm(op, n) => alu(c, op as u8, n),
        Op::Rlca => rot_a(c, 0),
        Op::Rrca => rot_a(c, 1),
        Op::Rla => rot_a(c, 2),
        Op::Rra => rot_a(c, 3),
        Op::Daa => daa(c),
        Op::Cpl => cpl(c),
        Op::Scf => scf(c),
        Op::Ccf => ccf(c),
        Op::Shift(sh, r) => {
            let v = r8(c, r);
            let v = cb_shift(c, sh as u8, v);
            set_r8(c, r, v);
        }
        Op::Bit(b, r) => {
            let v = r8(c, r);
            ops::bit(c, b, v);
        }
        Op::Res(b, r) => {
            let v = r8(c, r) & !(1 << b);
            set_r8(c, r, v);
        }
        Op::Set(b, r) => {
            let v = r8(c, r) | (1 << b);
            set_r8(c, r, v);
        }
        // Control flow is the native code's; reaching here is a back end's mistake.
        Op::Halt
        | Op::Jp(..)
        | Op::Jr(..)
        | Op::JpHl
        | Op::Call(..)
        | Op::Rst(_)
        | Op::Ret(_)
        | Op::Reti
        | Op::Illegal(_) => {
            panic!("exec at {at:#06x}: {} is control flow", insn.op)
        }
    }
}

/// A blob in executable memory, and its block starts.
pub struct Loaded {
    /// The executable mapping (none for code run in place).
    #[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
    _map: Option<memmap2::Mmap>,
    /// (bank, address, function) for every block start.
    pub entries: Vec<(u16, u16, NativeFn)>,
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        .ok_or_else(|| "the code blob is cut short".to_string())
}

/// Checks a blob's header; returns (function count, block count, code offset, code size).
fn header(b: &[u8]) -> Result<(usize, usize, usize, usize), String> {
    if b.get(..8) != Some(&MAGIC[..]) {
        return Err("not a code blob".into());
    }
    if u32_at(b, 8)? != FORMAT {
        return Err(format!(
            "code blob format {} (this program reads {FORMAT})",
            u32_at(b, 8)?
        ));
    }
    let target = u32_at(b, 12)?;
    if target != host_target() {
        return Err(format!(
            "code made for target {target}, this machine is {}",
            host_target()
        ));
    }
    if u32_at(b, 16)? as usize != rc_abi::offsets::HELPERS {
        return Err("the code blob expects another CPU layout".into());
    }
    Ok((
        u32_at(b, 20)? as usize,
        u32_at(b, 24)? as usize,
        u32_at(b, 28)? as usize,
        u32_at(b, 32)? as usize,
    ))
}

/// The block starts of a blob whose code is at `base` (executable, `size` bytes).
fn entries(
    b: &[u8],
    nf: usize,
    nb: usize,
    base: *const u8,
    size: usize,
) -> Result<Vec<(u16, u16, NativeFn)>, String> {
    let mut funcs = Vec::with_capacity(nf);
    for i in 0..nf {
        let off = u32_at(b, 36 + i * 8 + 4)? as usize;
        if off >= size {
            return Err("a function outside the code".into());
        }
        // SAFETY: `off` is inside the executable code, where the blob put a function of this
        // signature (made by rc-emit-native for this target, checked by `header`).
        let f: NativeFn = unsafe { std::mem::transmute(base.add(off)) };
        funcs.push(f);
    }
    let blocks_at = 36 + nf * 8;
    let mut out = Vec::with_capacity(nb);
    for i in 0..nb {
        let key = u32_at(b, blocks_at + i * 8)?;
        let fi = u32_at(b, blocks_at + i * 8 + 4)? as usize;
        let f = *funcs.get(fi).ok_or("a block of no function")?;
        out.push(((key >> 16) as u16, key as u16, f));
    }
    Ok(out)
}

/// Copies a blob made for this machine into executable memory.
#[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
pub fn load(b: &[u8]) -> Result<Loaded, String> {
    let (nf, nb, code_at, code_size) = header(b)?;
    let code = b
        .get(code_at..code_at + code_size)
        .ok_or("the code blob is cut short")?;
    let mut map = memmap2::MmapMut::map_anon(code_size.max(1)).map_err(|e| e.to_string())?;
    map[..code_size].copy_from_slice(code);
    let map = map.make_exec().map_err(|e| e.to_string())?;
    flush_instruction_cache(map.as_ptr(), code_size);
    let entries = entries(b, nf, nb, map.as_ptr(), code_size)?;
    Ok(Loaded {
        _map: Some(map),
        entries,
    })
}

/// The Switch gives homebrew no memory it may make executable: code comes only from the
/// program's own section ([`load_in_place`]).
#[cfg(target_os = "horizon")]
pub fn load(b: &[u8]) -> Result<Loaded, String> {
    header(b)?;
    Err("no executable memory on this system: the code must be inside the program".into())
}

/// A blob that is executable where it is, for good (iOS and the Switch: in the program's own
/// code section, signed with it or mapped executable with it): run in place, nothing copied or
/// mapped. The code is position independent.
pub fn load_in_place(b: &'static [u8]) -> Result<Loaded, String> {
    let (nf, nb, code_at, code_size) = header(b)?;
    if code_at.saturating_add(code_size) > b.len() {
        return Err("the code blob is cut short".into());
    }
    let entries = entries(b, nf, nb, b[code_at..].as_ptr(), code_size)?;
    Ok(Loaded {
        #[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
        _map: None,
        entries,
    })
}

/// The program's code section (iOS and the Switch, `rc_convert::section`): its directory names
/// each blob by its target; the blob for `target`, if the converter put one there.
pub fn section_blob(section: &'static [u8], target: &str) -> Option<&'static [u8]> {
    const SECTION_MAGIC: &[u8; 8] = b"RCCODES\0";
    const ENTRY: usize = 72;
    if section.len() < 12 || &section[..8] != SECTION_MAGIC {
        return None;
    }
    let count = u32_at(section, 8).ok()? as usize;
    (0..count).find_map(|i| {
        let e = 12 + i * ENTRY;
        let entry = section.get(e..e + ENTRY)?;
        let name = &entry[..64];
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(64)];
        if name != target.as_bytes() {
            return None;
        }
        let at = u32_at(entry, 64).ok()? as usize;
        let len = u32_at(entry, 68).ok()? as usize;
        section.get(at..at.checked_add(len)?)
    })
}

/// Freshly written code made visible to instruction fetch: Windows on ARM64 asks for it; Linux
/// does it when pages become executable, and x86 keeps its caches coherent.
#[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
fn flush_instruction_cache(base: *const u8, len: usize) {
    #[cfg(all(windows, target_arch = "aarch64"))]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn FlushInstructionCache(process: isize, base: *const u8, len: usize) -> i32;
        }
        // SAFETY: the range is the mapping just made executable; both calls only read it.
        unsafe {
            FlushInstructionCache(GetCurrentProcess(), base, len);
        }
    }
    let _ = (base, len);
}

/// The helpers for the browser's code module (`rc-emit-wasm` imports them as `rc.*`; the page
/// passes these exports of the player module).
///
/// # Safety
///
/// Each takes the CPU state the code module was called with: valid, and not otherwise borrowed
/// while the call runs.
#[cfg(target_family = "wasm")]
#[allow(clippy::missing_safety_doc)]
pub mod wasm {
    use super::*;

    #[no_mangle]
    pub unsafe extern "C" fn rc_h_exec(c: *mut Cpu, at: u32, bytes: u32) {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_exec(c, at, bytes) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_service(c: *mut Cpu, at: u32) -> u32 {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_service(c, at) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_call(c: *mut Cpu, target: u32) {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_call(c, target) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_halt(c: *mut Cpu, next: u32) -> u32 {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_halt(c, next) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_push16(c: *mut Cpu, v: u32) {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_push16(c, v) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_pop16(c: *mut Cpu) -> u32 {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_pop16(c) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_read_slow(c: *mut Cpu, a: u32) -> u32 {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_read_slow(c, a) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_write_slow(c: *mut Cpu, a: u32, v: u32) {
        // SAFETY: as above.
        unsafe { h_write_slow(c, a, v) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_cb_shift(c: *mut Cpu, op: u32, v: u32) -> u32 {
        // SAFETY: as above.
        unsafe { h_cb_shift(c, op, v) }
    }
    #[no_mangle]
    pub unsafe extern "C" fn rc_h_illegal(c: *mut Cpu, at: u32, op: u32) {
        // SAFETY: the code module passes the CPU state it was given.
        unsafe { h_illegal(c, at, op) }
    }
}
