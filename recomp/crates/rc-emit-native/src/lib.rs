// SPDX-License-Identifier: MIT
//! Lifted code as native machine code with Cranelift: what the converter makes on the player's
//! machine (or in the browser for the native systems), no Rust compiler needed.
//!
//! The same functions and blocks as `rc-emit-rust` (`rc_discover::layout`), each function
//! `extern "C" fn(cpu, start)`. Native code does the control flow, the cycle counting and the
//! deadline check itself: jumps within a function are branches, calls between lifted functions
//! direct calls (linked in the blob), returns and everything else leave through the dispatcher as
//! the Rust code does. An instruction's other work is a call to the runtime's `exec` helper, the
//! same operations as the Rust code's (`rc_abi::ops`), so the three ways of running the game
//! (interpreter, Rust, native) agree by construction and by the difftests. The helpers are reached
//! through the table at `Cpu::helpers` (`rc_runtime::native::helper`).
//!
//! The blob is position independent and needs no relocation when loaded (format: see
//! `rc_runtime::native`). The output is a function of the input only.

use cranelift_codegen::binemit::Reloc;
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::{
    self, condcodes::IntCC, types, AbiParam, ExtFuncData, ExternalName, InstBuilder, MemFlagsData,
    SigRef, Signature, UserExternalName, UserFuncName, Value,
};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use rc_abi::offsets;
use rc_discover::layout::{layout, Layout};
use rc_discover::{CodeMap, Loc};
use rc_sm83::{Cond, Flow, Op};
use std::collections::{BTreeMap, HashMap};

pub const MAGIC: &[u8; 8] = b"RCSM83NB";
pub const FORMAT: u32 = 1;

/// The helper numbers in `Cpu::helpers` (rc_runtime::native::helper).
mod helper {
    pub const EXEC: i32 = 0;
    pub const SERVICE: i32 = 1;
    pub const CALL: i32 = 2;
    pub const HALT: i32 = 3;
    pub const PUSH16: i32 = 4;
    pub const POP16: i32 = 5;
    pub const ILLEGAL: i32 = 6;
}

/// Field offsets in `Cpu`.
const FZ: i32 = offsets::FZ as i32;
const FC: i32 = FZ + 3;
const IME: i32 = offsets::IME as i32;
const PC: i32 = offsets::PC as i32;
const CYCLES: i32 = offsets::CYCLES as i32;
const DEADLINE: i32 = offsets::DEADLINE as i32;
const HELPERS: i32 = offsets::HELPERS as i32;
const H: i32 = 5;
const L: i32 = 6;

/// The machines and calling conventions code is made for (TechnoMageRecomp's numbering).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// x86-64 with the System V ABI: Linux, macOS on Intel.
    X64SysV,
    /// x86-64 Windows.
    X64Windows,
    /// ARM64 macOS and iOS.
    Arm64Apple,
    /// ARM64 Linux and Android.
    Arm64Linux,
    /// ARM64 Windows.
    Arm64Windows,
}

impl Target {
    pub const ALL: [Target; 5] = [
        Target::X64SysV,
        Target::X64Windows,
        Target::Arm64Apple,
        Target::Arm64Linux,
        Target::Arm64Windows,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Target::X64SysV => "x86_64-sysv",
            Target::X64Windows => "x86_64-windows",
            Target::Arm64Apple => "arm64-apple",
            Target::Arm64Linux => "arm64-linux",
            Target::Arm64Windows => "arm64-windows",
        }
    }

    pub fn from_name(s: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.name() == s)
    }

    pub fn id(self) -> u32 {
        match self {
            Target::X64SysV => 1,
            Target::X64Windows => 2,
            Target::Arm64Apple => 3,
            Target::Arm64Linux => 4,
            Target::Arm64Windows => 6,
        }
    }

    fn triple(self) -> &'static str {
        match self {
            Target::X64SysV => "x86_64-unknown-linux-gnu",
            Target::X64Windows => "x86_64-pc-windows-msvc",
            Target::Arm64Apple => "aarch64-apple-darwin",
            Target::Arm64Linux => "aarch64-unknown-linux-gnu",
            // Plain integer and pointer calls only: AAPCS64, as Windows on ARM64 has it (and
            // Cranelift never allocates x18, which Windows keeps for the thread).
            Target::Arm64Windows => "aarch64-unknown-linux-gnu",
        }
    }

    /// The machine this program runs on, if it is one of the targets.
    pub fn host() -> Option<Target> {
        if cfg!(target_arch = "x86_64") {
            Some(if cfg!(windows) {
                Target::X64Windows
            } else {
                Target::X64SysV
            })
        } else if cfg!(target_arch = "aarch64") {
            Some(if cfg!(target_vendor = "apple") {
                Target::Arm64Apple
            } else if cfg!(windows) {
                Target::Arm64Windows
            } else {
                Target::Arm64Linux
            })
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn key((b, a): Loc) -> u32 {
    (u32::from(b) << 16) | u32::from(a)
}

#[derive(Debug, Clone, Copy)]
enum CallKind {
    X64Rel32,
    Arm64Branch26,
}

struct Compiled {
    key: u32,
    code: Vec<u8>,
    calls: Vec<(u32, CallKind, u32, i64)>,
}

/// Compiles the code map for `target` into a blob.
pub fn compile(
    rom: &rc_gb::Rom<'_>,
    map: &CodeMap,
    inline_tables: &[Loc],
    target: Target,
) -> Result<Vec<u8>, Error> {
    let isa = isa(target)?;
    let lay = layout(map, inline_tables);
    let mut by_func: BTreeMap<Loc, Vec<Loc>> = BTreeMap::new();
    for (&at, &f) in &lay.owner {
        by_func.entry(f).or_default().push(at);
    }
    let mut compiled = Vec::with_capacity(by_func.len());
    let mut fctx = FunctionBuilderContext::new();
    for (&f, instrs) in &by_func {
        compiled.push(function(
            &isa,
            rom,
            map,
            &lay,
            inline_tables,
            f,
            instrs,
            &mut fctx,
        )?);
    }
    link(target, &compiled, &lay)
}

fn isa(target: Target) -> Result<OwnedTargetIsa, Error> {
    let err = |e: &dyn std::fmt::Display| Error(format!("{}: {e}", target.name()));
    let mut b = settings::builder();
    for (k, v) in [
        ("opt_level", "speed"),
        ("enable_verifier", "false"),
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
        ("is_pic", "false"),
    ] {
        b.set(k, v).map_err(|e| err(&e))?;
    }
    cranelift_codegen::isa::lookup_by_name(target.triple())
        .map_err(|e| err(&e))?
        .finish(settings::Flags::new(b))
        .map_err(|e| err(&e))
}

/// The emitter of one function.
struct Fx<'a, 'b> {
    b: FunctionBuilder<'b>,
    cpu: Value,
    ptr: ir::Type,
    lay: &'a Layout,
    map: &'a CodeMap,
    inline_tables: &'a [Loc],
    func: Loc,
    blocks: HashMap<u16, ir::Block>,
    ret: ir::Block,
    sigs: HashMap<&'static str, SigRef>,
    funcs: HashMap<u32, ir::FuncRef>,
    fsig: SigRef,
}

impl Fx<'_, '_> {
    fn flags() -> MemFlagsData {
        MemFlagsData::trusted()
    }

    fn load(&mut self, ty: ir::Type, off: i32) -> Value {
        self.b.ins().load(ty, Self::flags(), self.cpu, off)
    }

    fn store(&mut self, v: Value, off: i32) {
        self.b.ins().store(Self::flags(), v, self.cpu, off);
    }

    fn add_cycles(&mut self, n: i64) {
        if n == 0 {
            return;
        }
        let c = self.load(types::I64, CYCLES);
        let c = self.b.ins().iadd_imm_s(c, n);
        self.store(c, CYCLES);
    }

    fn set_pc(&mut self, pc: u16) {
        let v = self.b.ins().iconst(types::I16, i64::from(pc));
        self.store(v, PC);
    }

    /// Calls helper `n` with `args` (after the CPU) by signature `sig`.
    fn helper(&mut self, n: i32, sig: &'static str, args: &[Value]) -> Option<Value> {
        let table = self.load(self.ptr, HELPERS);
        let f = self
            .b
            .ins()
            .load(self.ptr, Self::flags(), table, n * self.ptr.bytes() as i32);
        let mut all = vec![self.cpu];
        all.extend_from_slice(args);
        let sr = self.sigs[sig];
        let call = self.b.ins().call_indirect(sr, f, &all);
        self.b.inst_results(call).first().copied()
    }

    fn imm32(&mut self, v: u32) -> Value {
        self.b.ins().iconst(types::I32, i64::from(v))
    }

    /// Leaves the function.
    fn leave(&mut self) {
        self.b.ins().jump(self.ret, &[]);
    }

    /// Continues at `t` (reached from `at` by a jump): a block of this function, or leaving.
    fn goto(&mut self, at: Loc, t: u16) {
        let l = match t {
            0x0000..=0x3fff => Some((0, t)),
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        };
        match l {
            Some(l)
                if self.lay.owner.get(&l) == Some(&self.func) && self.blocks.contains_key(&t) =>
            {
                let blk = self.blocks[&t];
                self.b.ins().jump(blk, &[]);
            }
            _ => {
                self.set_pc(t);
                self.leave();
            }
        }
    }

    /// A test of a condition: a 0/1 i8 that is nonzero when it holds.
    fn cond(&mut self, c: Cond) -> Value {
        let (off, want) = match c {
            Cond::NZ => (FZ, 0),
            Cond::Z => (FZ, 1),
            Cond::NC => (FC, 0),
            Cond::C => (FC, 1),
        };
        let f = self.load(types::I8, off);
        if want == 1 {
            f
        } else {
            self.b.ins().icmp_imm_u(IntCC::Equal, f, 0)
        }
    }

    /// The boundary before the instruction at `a`: the deadline check.
    fn boundary(&mut self, a: u16) {
        let c = self.load(types::I64, CYCLES);
        let d = self.load(types::I64, DEADLINE);
        let due = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, c, d);
        let svc = self.b.create_block();
        let go = self.b.create_block();
        self.b.ins().brif(due, svc, &[], go, &[]);
        self.b.switch_to_block(svc);
        let at = self.imm32(u32::from(a));
        let ok = self.helper(helper::SERVICE, "service", &[at]).unwrap();
        self.b.ins().brif(ok, go, &[], self.ret, &[]);
        self.b.switch_to_block(go);
    }

    /// A call to `t` whose return address is pushed; then the continuation `next`.
    fn call(&mut self, at: Loc, t: u16, next: u16) {
        let l = match t {
            0x0000..=0x3fff => Some((0, t)),
            0x4000..=0x7fff if at.0 != 0 => Some((at.0, t)),
            _ => None,
        };
        let callee = l.and_then(|l| {
            self.lay
                .owner
                .get(&l)
                .copied()
                .filter(|_| self.map.code.contains_key(&l))
        });
        let tv = self.imm32(u32::from(t));
        match callee {
            Some(f) => {
                let fr = match self.funcs.get(&key(f)) {
                    Some(&fr) => fr,
                    None => {
                        let name = self
                            .b
                            .func
                            .declare_imported_user_function(UserExternalName::new(0, key(f)));
                        let fr = self.b.import_function(ExtFuncData {
                            name: ExternalName::user(name),
                            signature: self.fsig,
                            colocated: true,
                            patchable: false,
                        });
                        self.funcs.insert(key(f), fr);
                        fr
                    }
                };
                self.b.ins().call(fr, &[self.cpu, tv]);
            }
            None => {
                self.helper(helper::CALL, "call", &[tv]);
            }
        }
        let nl = (at.0, next);
        if self.inline_tables.contains(&(0, t)) || !self.map.code.contains_key(&nl) {
            self.leave();
            return;
        }
        let pc = self.load(types::I16, PC);
        let back = self.b.ins().icmp_imm_u(IntCC::Equal, pc, i64::from(next));
        let cont = self.b.create_block();
        self.b.ins().brif(back, cont, &[], self.ret, &[]);
        self.b.switch_to_block(cont);
        self.goto(at, next);
    }

    /// One instruction; returns whether control falls through to the next one.
    fn insn(&mut self, rom: &rc_gb::Rom<'_>, at: Loc) -> bool {
        let a = at.1;
        let insn = self.map.code[&at].insn;
        let next = a.wrapping_add(u16::from(insn.len));
        self.boundary(a);
        let len = i64::from(insn.len);
        match insn.op {
            Op::Halt => {
                self.add_cycles(len);
                let nv = self.imm32(u32::from(next));
                let ok = self.helper(helper::HALT, "halt", &[nv]).unwrap();
                let go = self.b.create_block();
                self.b.ins().brif(ok, go, &[], self.ret, &[]);
                self.b.switch_to_block(go);
                true
            }
            Op::Jp(None, t) | Op::Jr(None, t) => {
                self.add_cycles(len + 1);
                self.goto(at, t);
                false
            }
            Op::Jp(Some(c), t) | Op::Jr(Some(c), t) => {
                self.add_cycles(len);
                let holds = self.cond(c);
                let taken = self.b.create_block();
                let go = self.b.create_block();
                self.b.ins().brif(holds, taken, &[], go, &[]);
                self.b.switch_to_block(taken);
                self.add_cycles(1);
                self.goto(at, t);
                self.b.switch_to_block(go);
                true
            }
            Op::JpHl => {
                self.add_cycles(len);
                let h = self.load(types::I8, H);
                let l = self.load(types::I8, L);
                let h = self.b.ins().uextend(types::I16, h);
                let l = self.b.ins().uextend(types::I16, l);
                let h = self.b.ins().ishl_imm_u(h, 8);
                let hl = self.b.ins().bor(h, l);
                self.store(hl, PC);
                self.leave();
                false
            }
            Op::Call(cc, t) => {
                self.add_cycles(len);
                let go = self.b.create_block();
                if let Some(c) = cc {
                    let holds = self.cond(c);
                    let taken = self.b.create_block();
                    self.b.ins().brif(holds, taken, &[], go, &[]);
                    self.b.switch_to_block(taken);
                }
                self.add_cycles(1);
                let nv = self.imm32(u32::from(next));
                self.helper(helper::PUSH16, "push16", &[nv]);
                self.call(at, t, next);
                if cc.is_some() {
                    self.b.switch_to_block(go);
                    true
                } else {
                    // `go` is unused: give it a terminator.
                    self.b.switch_to_block(go);
                    self.leave();
                    false
                }
            }
            Op::Rst(t) => {
                self.add_cycles(len + 1);
                let nv = self.imm32(u32::from(next));
                self.helper(helper::PUSH16, "push16", &[nv]);
                self.call(at, t, next);
                false
            }
            Op::Ret(cc) => {
                self.add_cycles(len);
                let go = self.b.create_block();
                if let Some(c) = cc {
                    self.add_cycles(1);
                    let holds = self.cond(c);
                    let taken = self.b.create_block();
                    self.b.ins().brif(holds, taken, &[], go, &[]);
                    self.b.switch_to_block(taken);
                }
                let v = self.helper(helper::POP16, "pop16", &[]).unwrap();
                let v = self.b.ins().ireduce(types::I16, v);
                self.store(v, PC);
                self.add_cycles(1);
                self.leave();
                self.b.switch_to_block(go);
                if cc.is_some() {
                    true
                } else {
                    self.leave();
                    false
                }
            }
            Op::Reti => {
                self.add_cycles(len);
                let v = self.helper(helper::POP16, "pop16", &[]).unwrap();
                let v = self.b.ins().ireduce(types::I16, v);
                self.store(v, PC);
                self.add_cycles(1);
                let one = self.b.ins().iconst(types::I8, 1);
                self.store(one, IME);
                let zero = self.b.ins().iconst(types::I64, 0);
                self.store(zero, DEADLINE);
                self.leave();
                false
            }
            Op::Illegal(op) => {
                let av = self.imm32(u32::from(a));
                let ov = self.imm32(u32::from(op));
                self.helper(helper::ILLEGAL, "illegal", &[av, ov]);
                self.leave();
                false
            }
            _ => {
                // Everything else: the runtime's `exec` (it counts the fetch cycles too).
                let mut bytes = [0u8; 4];
                for (i, x) in bytes.iter_mut().enumerate().take(usize::from(insn.len)) {
                    *x = rom.byte(usize::from(at.0), a.wrapping_add(i as u16));
                }
                let av = self.imm32(u32::from(a));
                let bv = self.imm32(u32::from_le_bytes(bytes));
                self.helper(helper::EXEC, "exec", &[av, bv]);
                true
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn function(
    isa: &OwnedTargetIsa,
    rom: &rc_gb::Rom<'_>,
    map: &CodeMap,
    lay: &Layout,
    inline_tables: &[Loc],
    f: Loc,
    instrs: &[Loc],
    fctx: &mut FunctionBuilderContext,
) -> Result<Compiled, Error> {
    let ptr = isa.pointer_type();
    let cc: CallConv = isa.default_call_conv();
    let mut sig = Signature::new(cc);
    sig.params.push(AbiParam::new(ptr));
    sig.params.push(AbiParam::new(types::I32));
    let mut func = ir::Function::with_name_signature(UserFuncName::user(0, key(f)), sig.clone());
    {
        let mut b = FunctionBuilder::new(&mut func, fctx);
        let mk = |params: &[ir::Type], ret: Option<ir::Type>| {
            let mut s = Signature::new(cc);
            s.params.push(AbiParam::new(ptr));
            for &p in params {
                s.params.push(AbiParam::new(p));
            }
            if let Some(r) = ret {
                s.returns.push(AbiParam::new(r));
            }
            s
        };
        let i32t = types::I32;
        let mut sigs = HashMap::new();
        for (name, s) in [
            ("exec", mk(&[i32t, i32t], None)),
            ("service", mk(&[i32t], Some(i32t))),
            ("call", mk(&[i32t], None)),
            ("halt", mk(&[i32t], Some(i32t))),
            ("push16", mk(&[i32t], None)),
            ("pop16", mk(&[], Some(i32t))),
            ("illegal", mk(&[i32t, i32t], None)),
        ] {
            sigs.insert(name, b.import_signature(s));
        }
        let fsig = b.import_signature(sig.clone());
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let cpu = b.block_params(entry)[0];
        let start = b.block_params(entry)[1];
        let ret = b.create_block();
        let fallback = b.create_block();
        let mut blocks = HashMap::new();
        for &at in instrs {
            if lay.blocks.contains(&at) {
                blocks.insert(at.1, b.create_block());
            }
        }
        let mut sw = Switch::new();
        for (&a, &blk) in &blocks {
            sw.set_entry(u128::from(a), blk);
        }
        sw.emit(&mut b, start, fallback);
        let mut fx = Fx {
            b,
            cpu,
            ptr,
            lay,
            map,
            inline_tables,
            func: f,
            blocks,
            ret,
            sigs,
            funcs: HashMap::new(),
            fsig,
        };
        // An entry that is not a block start: leave with pc = start.
        fx.b.switch_to_block(fallback);
        let s16 = fx.b.ins().ireduce(types::I16, start);
        fx.store(s16, PC);
        fx.leave();
        // The instructions, in address order; a block runs on until control leaves it.
        let mut open = false;
        let mut expected: Option<Loc> = None;
        for &at in instrs {
            let starts = fx.blocks.contains_key(&at.1);
            if starts {
                let blk = fx.blocks[&at.1];
                if open {
                    // Falls through into the next block.
                    fx.b.ins().jump(blk, &[]);
                }
                fx.b.switch_to_block(blk);
                open = true;
            } else if !open || expected != Some(at) {
                // Not reachable by falling through, and no block starts here: an island that
                // only a branch could reach, which would be a block. Skip it.
                continue;
            }
            let falls = fx.insn(rom, at);
            let insn = map.code[&at].insn;
            let next = (at.0, at.1.wrapping_add(u16::from(insn.len)));
            if falls {
                if lay.owner.get(&next) == Some(&f) {
                    expected = Some(next);
                    if !fx.blocks.contains_key(&next.1) && !instrs.contains(&next) {
                        fx.set_pc(next.1);
                        fx.leave();
                        open = false;
                    }
                } else {
                    fx.set_pc(next.1);
                    fx.leave();
                    open = false;
                    expected = None;
                }
            } else {
                open = false;
                expected = None;
            }
            let _ = Flow::Next;
        }
        if open {
            if let Some(e) = expected {
                fx.set_pc(e.1);
            }
            fx.leave();
        }
        fx.b.switch_to_block(ret);
        fx.b.ins().return_(&[]);
        fx.b.seal_all_blocks();
        fx.b.finalize(isa.frontend_config());
    }
    let mut ctx = Context::for_function(func);
    let code = ctx
        .compile(&**isa, &mut ControlPlane::default())
        .map_err(|e| {
            Error(format!(
                "function {}: {:?}",
                rc_discover::fmt_loc(f),
                e.inner
            ))
        })?;
    let bytes = code.code_buffer().to_vec();
    let relocs = code.buffer.relocs().to_vec();
    let names = ctx.func.params.user_named_funcs();
    let mut calls = Vec::new();
    for r in &relocs {
        let kind = match r.kind {
            Reloc::X86CallPCRel4 | Reloc::X86CallPLTRel4 => CallKind::X64Rel32,
            Reloc::Arm64Call => CallKind::Arm64Branch26,
            k => {
                return Err(Error(format!(
                    "function {}: relocation {k:?}",
                    rc_discover::fmt_loc(f)
                )))
            }
        };
        let target = match &r.target {
            cranelift_codegen::RelocTarget::ExternalName(ExternalName::User(n)) => names[*n].index,
            t => {
                return Err(Error(format!(
                    "function {}: relocation to {t:?}",
                    rc_discover::fmt_loc(f)
                )))
            }
        };
        calls.push((r.offset, kind, target, r.addend));
    }
    Ok(Compiled {
        key: key(f),
        code: bytes,
        calls,
    })
}

fn put(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Lays the functions out in one code area, resolves the calls between them and writes the
/// tables.
fn link(target: Target, funcs: &[Compiled], lay: &Layout) -> Result<Vec<u8>, Error> {
    let mut order: Vec<&Compiled> = funcs.iter().collect();
    order.sort_by_key(|f| f.key);
    let mut code = Vec::new();
    let mut at: HashMap<u32, usize> = HashMap::new();
    for f in &order {
        while code.len() % 16 != 0 {
            code.push(0);
        }
        at.insert(f.key, code.len());
        code.extend_from_slice(&f.code);
    }
    for f in &order {
        let base = at[&f.key];
        for &(off, kind, target, addend) in &f.calls {
            let site = base + off as usize;
            let to = *at
                .get(&target)
                .ok_or_else(|| Error(format!("call to {target:#x}, which is not compiled")))?;
            let d = to as i64 + addend - site as i64;
            match kind {
                CallKind::X64Rel32 => {
                    let d = i32::try_from(d).map_err(|_| Error("call out of range".into()))?;
                    code[site..site + 4].copy_from_slice(&d.to_le_bytes());
                }
                CallKind::Arm64Branch26 => {
                    if d % 4 != 0 || !(-(1 << 27)..(1 << 27)).contains(&d) {
                        return Err(Error("call out of range".into()));
                    }
                    let mut w = [0u8; 4];
                    w.copy_from_slice(&code[site..site + 4]);
                    let insn = u32::from_le_bytes(w);
                    let insn = (insn & 0xfc00_0000) | (((d >> 2) as u32) & 0x03ff_ffff);
                    code[site..site + 4].copy_from_slice(&insn.to_le_bytes());
                }
            }
        }
    }
    let index: HashMap<u32, u32> = order
        .iter()
        .enumerate()
        .map(|(i, f)| (f.key, i as u32))
        .collect();
    let mut tables = Vec::new();
    for f in &order {
        put(&mut tables, f.key);
        put(&mut tables, at[&f.key] as u32);
    }
    let mut nb = 0u32;
    for &b in &lay.blocks {
        if let Some(&f) = lay.owner.get(&b) {
            put(&mut tables, key(b));
            put(&mut tables, index[&key(f)]);
            nb += 1;
        }
    }
    let header = 36;
    let code_at = (header + tables.len()).div_ceil(64) * 64;
    let mut out = Vec::with_capacity(code_at + code.len());
    out.extend_from_slice(MAGIC);
    put(&mut out, FORMAT);
    put(&mut out, target.id());
    put(&mut out, HELPERS as u32);
    put(&mut out, order.len() as u32);
    put(&mut out, nb);
    put(&mut out, code_at as u32);
    put(&mut out, code.len() as u32);
    out.extend_from_slice(&tables);
    out.resize(code_at, 0);
    out.extend_from_slice(&code);
    Ok(out)
}
