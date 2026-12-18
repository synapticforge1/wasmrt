// SPDX-License-Identifier: MIT OR Apache-2.0
//! W16 item 6, phase 0 (the SPIKE): a **register machine** for the functions it covers.
//!
//! A covered function is lowered once, at its first call, from the stack IR into [`SOp`]s whose operands are
//! **slots** in one per-frame array: the locals first, then one slot for each operand-stack height
//! (`design-w16-register-machine.md` §4). Every other function runs on [`super::run`] as before; a lowered
//! function calls them, and they call it, through [`super::call_function`], so the two mix freely.
//!
//! **What phase 0 covers:** i32 / i64 constants, arithmetic, comparisons, `eqz`, `extend` / `wrap`, locals,
//! `drop`, `select`, `block` / `loop` / `if` / `else` / `end` with no parameters and at most one result, `br`,
//! `br_if`, `return`, `call`, `nop`, `unreachable`, and i32 / i64 loads and stores. A body with anything else,
//! or with a local or result that is not a number, is not lowered ([`lower`] answers `None`).
//!
//! **The translation.** The operand stack becomes slot `locals + height`, so every value has a home that the
//! lowering knows. A `local.get` or a constant emits nothing: it stays a reference to the local's slot or an
//! immediate until an op consumes it, so `i32.add (local.get $i) (i32.const 1)` is one op. The one hazard is a
//! `local.set` / `local.tee` while a reference to that local is still waiting on the stack: those references are
//! copied into their own slots first. At every `block`, `loop`, `if` and branch target the stack is put into its
//! slots ("canonical"), so every path into a join agrees on where each value is.
//!
//! Peepholes: an op whose result is stored straight into a local writes the local (`local.set` after an add);
//! a compare (or `eqz`) consumed by `br_if` or `if` becomes one compare-and-branch op. Neither fires across a
//! label, where another path could arrive between the two ops.
//!
//! **What does not change:** a trap reports the offset of the Wasm instruction that caused it (each op keeps its
//! index in the stack IR); a branch back to a `loop` is one iteration ([`super::Pools::tick`]); calls deepen the
//! native stack as before, under the same depth cap, and a frame waiting on a call is charged its slots
//! (contract v50). The slot array is reserved fallibly, its size known at lowering, so nothing grows while the
//! function runs (C71, H5).

use alloc::boxed::Box;
use alloc::vec::Vec;

use super::{
    as_i32, as_i64, bin_i32, bin_i64, cmp_i32, cmp_i64, i32_value, i64_value, mem_at, Pools, Result, Trap,
    Value,
};
use crate::module::Module;
use crate::opcode::{BlockType, Imm, Instr, Op};
use crate::types::ValType;

/// One slot op. `a`, `b`, `c` are slots or targets as [`K`] says; `x` an immediate; `pc` the index in the stack IR
/// of the instruction this op came from, for the trap offset.
#[derive(Clone, Copy, Debug)]
pub(super) struct SOp {
    k: K,
    /// A branch back to a `loop`: spend one iteration when taken.
    back: bool,
    /// The opcode byte, for the generic arithmetic and compare kinds.
    code: u8,
    a: u32,
    b: u32,
    c: u32,
    x: i64,
    pc: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum K {
    /// `a ← b`
    Copy,
    /// `a ← x` (the value's bits, zero-extended)
    Const,
    /// `a ← b + c` and the other hot i32 / i64 arithmetic, and the same with `x` for `c`
    Add32,
    Add32Imm,
    Sub32,
    Sub32Imm,
    Add64,
    Add64Imm,
    Sub64,
    Sub64Imm,
    /// `a ← b op c` / `a ← b op x` for any i32 / i64 binary op, by `code`
    Bin32,
    Bin32Imm,
    Bin64,
    Bin64Imm,
    /// `a ← (b cmp c)` / `(b cmp x)`, by `code`
    Cmp32,
    Cmp32Imm,
    Cmp64,
    Cmp64Imm,
    Eqz32,
    Eqz64,
    ExtendU,
    ExtendS,
    Wrap,
    /// `a ← if slot x != 0 { b } else { c }`
    Select,
    /// jump to `c`
    Br,
    /// jump to `c` if `b != 0` / `b == 0`
    BrNz,
    BrZ,
    /// jump to `c` if `(a cmp b)` / `(a cmp x)`, by `code`
    BrCmp32,
    BrCmp32Imm,
    BrCmp64,
    BrCmp64Imm,
    /// call function `x` with the `c` arguments in slots `b..`; its results land in slots `b..`
    Call,
    /// return the `c` values in slots `b..`
    Return,
    /// `a ← memory0[b + x]`, by `code` (the load's opcode)
    Load,
    /// `memory0[a + x] ← b`, by `code` (the store's opcode)
    Store,
    Unreachable,
}

/// A lowered body: its ops, and how many slots a frame of it needs.
pub(super) struct Lowered {
    ops: Box<[SOp]>,
    n_slots: u32,
    n_results: u32,
}

impl Lowered {
    /// The stack-IR index of the instruction op `i` came from, for a trap's offset.
    pub(super) fn source_pc(&self, i: usize) -> usize {
        self.ops.get(i).map_or(usize::MAX, |o| o.pc as usize)
    }
}

/// A value waiting on the abstract operand stack.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opnd {
    /// In slot `locals + height`: its home.
    Home,
    /// Still the local's own slot (a `local.get` not yet copied).
    Local(u32),
    /// An immediate not yet written anywhere.
    Imm(i64),
}

struct Ctrl {
    is_loop: bool,
    /// The stack height at the construct's start: its results go to the slots from here.
    height: u32,
    results: u32,
    /// Where a branch to a `loop` jumps.
    start: u32,
    /// Branches to this block's end, to patch when it is reached.
    fixups: Vec<usize>,
    /// An `if`'s branch to its `else` (or its `end`, with no `else`).
    else_fixup: Option<usize>,
}

struct Lowering<'m> {
    module: &'m Module,
    arity: &'m [(u32, u32)],
    locals: u32,
    ops: Vec<SOp>,
    stack: Vec<Opnd>,
    ctrls: Vec<Ctrl>,
    max_height: u32,
    /// `ops.len()` when a label was last bound: an op at or after it may be reached by a jump, so no peephole
    /// may merge it with the op before.
    label_at: usize,
    pc: u32,
}

/// Why a body is not lowered: phase 0 covers only part of the language.
struct NotCovered;

type L<T> = core::result::Result<T, NotCovered>;

fn op(k: K, a: u32, b: u32, c: u32, x: i64, pc: u32) -> SOp {
    SOp { k, back: false, code: 0, a, b, c, x, pc }
}

impl Lowering<'_> {
    fn height(&self) -> u32 {
        self.stack.len() as u32
    }
    fn home(&self, h: u32) -> u32 {
        self.locals + h
    }
    fn emit(&mut self, o: SOp) -> usize {
        self.ops.push(o);
        self.ops.len() - 1
    }
    fn push(&mut self, o: Opnd) {
        self.stack.push(o);
        self.max_height = self.max_height.max(self.height());
    }
    fn pop(&mut self) -> L<(u32, Opnd)> {
        let o = self.stack.pop().ok_or(NotCovered)?;
        Ok((self.height(), o))
    }
    /// Put the value at height `h` into its home slot.
    fn materialize(&mut self, h: u32) {
        let home = self.home(h);
        match self.stack[h as usize] {
            Opnd::Home => {}
            Opnd::Local(l) => {
                self.emit(op(K::Copy, home, l, 0, 0, self.pc));
            }
            Opnd::Imm(v) => {
                self.emit(op(K::Const, home, 0, 0, v, self.pc));
            }
        }
        self.stack[h as usize] = Opnd::Home;
    }
    /// Every value on the stack into its home: at a block boundary, so every path agrees.
    fn canonical(&mut self) {
        for h in 0..self.height() {
            self.materialize(h);
        }
    }
    /// The slot an operand at height `h` can be read from, writing an immediate home first.
    fn reg(&mut self, h: u32, o: Opnd) -> u32 {
        match o {
            Opnd::Home => self.home(h),
            Opnd::Local(l) => l,
            Opnd::Imm(v) => {
                let home = self.home(h);
                self.emit(op(K::Const, home, 0, 0, v, self.pc));
                home
            }
        }
    }
    fn bind_label(&mut self) -> u32 {
        self.label_at = self.ops.len();
        self.ops.len() as u32
    }
    /// Whether the last op may be merged with the next: it exists and no jump lands between them.
    fn last_mergeable(&self) -> Option<usize> {
        (self.ops.len() > self.label_at).then(|| self.ops.len() - 1)
    }

    fn binop(&mut self, k: K, kimm: K, code: u8) -> L<()> {
        let (hb, b) = self.pop()?;
        let (ha, a) = self.pop()?;
        let ra = self.reg(ha, a);
        let dst = self.home(ha);
        let mut o = match b {
            Opnd::Imm(v) => op(kimm, dst, ra, 0, v, self.pc),
            _ => {
                let rb = self.reg(hb, b);
                op(k, dst, ra, rb, 0, self.pc)
            }
        };
        o.code = code;
        self.emit(o);
        self.push(Opnd::Home);
        Ok(())
    }

    fn unop(&mut self, k: K) -> L<()> {
        let (h, a) = self.pop()?;
        let ra = self.reg(h, a);
        let dst = self.home(h);
        self.emit(op(k, dst, ra, 0, 0, self.pc));
        self.push(Opnd::Home);
        Ok(())
    }

    /// Before writing local `l`: every value still referring to it moves to its home.
    fn protect_local(&mut self, l: u32) {
        for h in 0..self.height() {
            if self.stack[h as usize] == Opnd::Local(l) {
                self.materialize(h);
            }
        }
    }

    fn set_local(&mut self, l: u32, tee: bool) -> L<()> {
        let (h, v) = self.pop()?;
        let others_refer = self.stack.contains(&Opnd::Local(l));
        let home = self.home(h);
        // The peephole: the op that just computed the value writes the local itself.
        if v == Opnd::Home && !others_refer
            && let Some(i) = self.last_mergeable()
        {
            let last = self.ops[i];
            let writes_home = !matches!(last.k, K::Br | K::BrNz | K::BrZ | K::BrCmp32 | K::BrCmp32Imm | K::BrCmp64
                | K::BrCmp64Imm | K::Call | K::Return | K::Store | K::Unreachable);
            if writes_home && last.a == home {
                self.ops[i].a = l;
                self.push_after_set(l, tee);
                return Ok(());
            }
        }
        self.protect_local(l);
        match v {
            Opnd::Home => {
                self.emit(op(K::Copy, l, home, 0, 0, self.pc));
            }
            Opnd::Local(src) if src == l => {}
            Opnd::Local(src) => {
                self.emit(op(K::Copy, l, src, 0, 0, self.pc));
            }
            Opnd::Imm(x) => {
                self.emit(op(K::Const, l, 0, 0, x, self.pc));
            }
        }
        self.push_after_set(l, tee);
        Ok(())
    }

    fn push_after_set(&mut self, l: u32, tee: bool) {
        if tee {
            self.push(Opnd::Local(l));
        }
    }

    /// The result count of a block type phase 0 covers: no parameters, at most one numeric result.
    fn block_results(&self, bt: BlockType) -> L<u32> {
        match bt {
            BlockType::Empty => Ok(0),
            BlockType::Value(ValType::I32 | ValType::I64) => Ok(1),
            _ => Err(NotCovered),
        }
    }

    /// Move the top `n` values into the slots from height `to`, for a branch or a block's end.
    fn move_results(&mut self, n: u32, to: u32) {
        let top = self.height();
        for i in 0..n {
            let h = top - n + i;
            let dst = self.home(to + i);
            match self.stack[h as usize] {
                Opnd::Home if h == to + i => {}
                Opnd::Home => {
                    let src = self.home(h);
                    self.emit(op(K::Copy, dst, src, 0, 0, self.pc));
                }
                Opnd::Local(l) => {
                    self.emit(op(K::Copy, dst, l, 0, 0, self.pc));
                }
                Opnd::Imm(v) => {
                    self.emit(op(K::Const, dst, 0, 0, v, self.pc));
                }
            }
        }
    }

    /// A jump to label `depth`: its target, or a fixup to patch at the block's end.
    fn jump(&mut self, mut o: SOp, depth: u32) -> L<()> {
        let n = self.ctrls.len();
        let t = n.checked_sub(1 + depth as usize).ok_or(NotCovered)?;
        if self.ctrls[t].is_loop {
            o.c = self.ctrls[t].start;
            o.back = true;
            self.emit(o);
        } else {
            let i = self.emit(o);
            self.ctrls[t].fixups.push(i);
        }
        Ok(())
    }

    fn branch_arity(&self, depth: u32) -> L<(u32, u32)> {
        let t = self.ctrls.len().checked_sub(1 + depth as usize).ok_or(NotCovered)?;
        let c = &self.ctrls[t];
        Ok((if c.is_loop { 0 } else { c.results }, c.height))
    }

    /// A conditional jump on the popped condition, `when_nonzero` or on zero; a compare or `eqz` that just
    /// produced the condition is folded into it.
    fn cond_jump(&mut self, when_nonzero: bool) -> L<SOp> {
        let (h, cond) = self.pop()?;
        let home = self.home(h);
        if cond == Opnd::Home
            && let Some(i) = self.last_mergeable()
            && self.ops[i].a == home
        {
            let last = self.ops[i];
            let fused = match last.k {
                K::Cmp32 | K::Cmp32Imm | K::Cmp64 | K::Cmp64Imm => {
                    let k = match last.k {
                        K::Cmp32 => K::BrCmp32,
                        K::Cmp32Imm => K::BrCmp32Imm,
                        K::Cmp64 => K::BrCmp64,
                        _ => K::BrCmp64Imm,
                    };
                    let code = if when_nonzero { last.code } else { invert(last.code) };
                    Some(SOp { k, back: false, code, a: last.b, b: last.c, c: 0, x: last.x, pc: self.pc })
                }
                K::Eqz32 => Some(op(if when_nonzero { K::BrZ } else { K::BrNz }, 0, last.b, 0, 0, self.pc)),
                _ => None,
            };
            if let Some(f) = fused {
                self.ops.pop();
                return Ok(f);
            }
        }
        let r = self.reg(h, cond);
        Ok(op(if when_nonzero { K::BrNz } else { K::BrZ }, 0, r, 0, 0, self.pc))
    }

    /// Skip to the end of the construct the code after an unconditional branch sits in: it never runs.
    fn skip_dead(ir: &[Instr], mut i: usize) -> usize {
        let mut depth = 0u32;
        while i < ir.len() {
            match ir[i].op {
                Op::Block | Op::Loop | Op::If => depth += 1,
                Op::Else if depth == 0 => return i,
                Op::End if depth == 0 => return i,
                Op::End => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        i
    }

    fn end_block(&mut self, c: Ctrl, here: u32) {
        for i in c.fixups {
            self.ops[i].c = here;
        }
        if let Some(i) = c.else_fixup {
            self.ops[i].c = here;
        }
    }
}

/// The opposite comparison, for a branch taken when a compare is FALSE.
fn invert(code: u8) -> u8 {
    match code {
        0x46 => 0x47,
        0x47 => 0x46,
        0x48 => 0x4e, // lt_s → ge_s
        0x49 => 0x4f,
        0x4a => 0x4c, // gt_s → le_s
        0x4b => 0x4d,
        0x4c => 0x4a,
        0x4d => 0x4b,
        0x4e => 0x48,
        0x4f => 0x49,
        0x51 => 0x52,
        0x52 => 0x51,
        0x53 => 0x59,
        0x54 => 0x5a,
        0x55 => 0x57,
        0x56 => 0x58,
        0x57 => 0x55,
        0x58 => 0x56,
        0x59 => 0x53,
        _ => 0x54, // 0x5a ge_u → lt_u
    }
}

/// An i32 / i64 arithmetic op's opcode byte and width, or `None`.
fn arith(o: Op) -> Option<(u8, bool)> {
    use Op::*;
    let c32 = match o {
        I32Add => 0x6a, I32Sub => 0x6b, I32Mul => 0x6c, I32DivS => 0x6d, I32DivU => 0x6e, I32RemS => 0x6f,
        I32RemU => 0x70, I32And => 0x71, I32Or => 0x72, I32Xor => 0x73, I32Shl => 0x74, I32ShrS => 0x75,
        I32ShrU => 0x76, I32Rotl => 0x77, I32Rotr => 0x78,
        _ => 0,
    };
    if c32 != 0 {
        return Some((c32, false));
    }
    let c64 = match o {
        I64Add => 0x7c, I64Sub => 0x7d, I64Mul => 0x7e, I64DivS => 0x7f, I64DivU => 0x80, I64RemS => 0x81,
        I64RemU => 0x82, I64And => 0x83, I64Or => 0x84, I64Xor => 0x85, I64Shl => 0x86, I64ShrS => 0x87,
        I64ShrU => 0x88, I64Rotl => 0x89, I64Rotr => 0x8a,
        _ => 0,
    };
    (c64 != 0).then_some((c64, true))
}

/// An i32 / i64 comparison's opcode byte and width, or `None`.
fn compare(o: Op) -> Option<(u8, bool)> {
    use Op::*;
    Some(match o {
        I32Eq => (0x46, false), I32Ne => (0x47, false), I32LtS => (0x48, false), I32LtU => (0x49, false),
        I32GtS => (0x4a, false), I32GtU => (0x4b, false), I32LeS => (0x4c, false), I32LeU => (0x4d, false),
        I32GeS => (0x4e, false), I32GeU => (0x4f, false),
        I64Eq => (0x51, true), I64Ne => (0x52, true), I64LtS => (0x53, true), I64LtU => (0x54, true),
        I64GtS => (0x55, true), I64GtU => (0x56, true), I64LeS => (0x57, true), I64LeU => (0x58, true),
        I64GeS => (0x59, true), I64GeU => (0x5a, true),
        _ => return None,
    })
}

/// Lower a body, or `None` when it uses anything phase 0 does not cover (it then runs on [`super::run`]).
/// `locals` counts the parameters; `local_types` are every local's types, parameters first.
pub(super) fn lower(
    ir: &[Instr],
    module: &Module,
    arity: &[(u32, u32)],
    local_types: &[ValType],
    results: &[ValType],
) -> Option<Lowered> {
    let numeric = |t: &ValType| matches!(*t, ValType::I32 | ValType::I64);
    if !local_types.iter().all(numeric) || !results.iter().all(numeric) {
        return None;
    }
    let locals = u32::try_from(local_types.len()).ok()?;
    let n_results = results.len() as u32;
    let mut lw = Lowering {
        module,
        arity,
        locals,
        ops: Vec::new(),
        stack: Vec::new(),
        ctrls: Vec::new(),
        max_height: 0,
        label_at: 0,
        pc: 0,
    };
    // The function itself is the outermost block: a branch to it returns.
    lw.ctrls.push(Ctrl { is_loop: false, height: 0, results: n_results, start: 0, fixups: Vec::new(), else_fixup: None });
    let mut i = 0usize;
    while i < ir.len() {
        lw.pc = i as u32;
        if lower_one(&mut lw, ir, &mut i).is_err() {
            return None;
        }
    }
    let n_slots = locals.checked_add(lw.max_height)?;
    let _ = lw.module;
    Some(Lowered { ops: lw.ops.into_boxed_slice(), n_slots, n_results })
}

/// Lower `ir[*i]` and advance `*i` (past dead code after an unconditional branch, too).
fn lower_one(lw: &mut Lowering, ir: &[Instr], i: &mut usize) -> L<()> {
    let instr = &ir[*i];
    let pc = lw.pc;
    let mut after_jump = false;
    match instr.op {
        Op::Nop => {}
        Op::LocalGet => {
            let Imm::Local(l) = instr.imm else { return Err(NotCovered) };
            lw.push(Opnd::Local(l));
        }
        Op::LocalSet | Op::LocalTee => {
            let Imm::Local(l) = instr.imm else { return Err(NotCovered) };
            lw.set_local(l, instr.op == Op::LocalTee)?;
        }
        Op::I32Const => {
            let Imm::I32(v) = instr.imm else { return Err(NotCovered) };
            lw.push(Opnd::Imm(i64::from(v as u32)));
        }
        Op::I64Const => {
            let Imm::I64(v) = instr.imm else { return Err(NotCovered) };
            lw.push(Opnd::Imm(v));
        }
        Op::Drop => {
            lw.pop()?;
        }
        Op::Select | Op::SelectT => {
            let (hc, c) = lw.pop()?;
            let (hb, b) = lw.pop()?;
            let (ha, a) = lw.pop()?;
            let rc = lw.reg(hc, c);
            let rb = lw.reg(hb, b);
            let ra = lw.reg(ha, a);
            let dst = lw.home(ha);
            lw.emit(op(K::Select, dst, ra, rb, i64::from(rc), pc));
            lw.push(Opnd::Home);
        }
        Op::I32Eqz => lw.unop(K::Eqz32)?,
        Op::I64Eqz => lw.unop(K::Eqz64)?,
        Op::I64ExtendI32U => lw.unop(K::ExtendU)?,
        Op::I64ExtendI32S => lw.unop(K::ExtendS)?,
        Op::I32WrapI64 => lw.unop(K::Wrap)?,
        o if arith(o).is_some() => {
            let (code, wide) = arith(o).ok_or(NotCovered)?;
            let (k, kimm) = match (code, wide) {
                (0x6a, _) => (K::Add32, K::Add32Imm),
                (0x6b, _) => (K::Sub32, K::Sub32Imm),
                (0x7c, _) => (K::Add64, K::Add64Imm),
                (0x7d, _) => (K::Sub64, K::Sub64Imm),
                (_, false) => (K::Bin32, K::Bin32Imm),
                (_, true) => (K::Bin64, K::Bin64Imm),
            };
            lw.binop(k, kimm, code)?;
        }
        o if compare(o).is_some() => {
            let (code, wide) = compare(o).ok_or(NotCovered)?;
            if wide {
                lw.binop(K::Cmp64, K::Cmp64Imm, code)?;
            } else {
                lw.binop(K::Cmp32, K::Cmp32Imm, code)?;
            }
        }
        Op::I32Load | Op::I64Load | Op::I32Store | Op::I64Store => {
            let Imm::Mem(ma) = instr.imm else { return Err(NotCovered) };
            if ma.memory != 0 {
                return Err(NotCovered);
            }
            let off = i64::try_from(ma.offset).map_err(|_| NotCovered)?;
            let code = match instr.op {
                Op::I32Load => 0x28,
                Op::I64Load => 0x29,
                Op::I32Store => 0x36,
                _ => 0x37,
            };
            if matches!(instr.op, Op::I32Load | Op::I64Load) {
                let (h, a) = lw.pop()?;
                let ra = lw.reg(h, a);
                let dst = lw.home(h);
                let mut o = op(K::Load, dst, ra, 0, off, pc);
                o.code = code;
                lw.emit(o);
                lw.push(Opnd::Home);
            } else {
                let (hv, v) = lw.pop()?;
                let (ha, a) = lw.pop()?;
                let rv = lw.reg(hv, v);
                let ra = lw.reg(ha, a);
                let mut o = op(K::Store, ra, rv, 0, off, pc);
                o.code = code;
                lw.emit(o);
            }
        }
        Op::Block | Op::Loop => {
            let Imm::BlockType(bt) = instr.imm else { return Err(NotCovered) };
            let results = lw.block_results(bt)?;
            lw.canonical();
            let start = lw.bind_label();
            let height = lw.height();
            lw.ctrls.push(Ctrl { is_loop: instr.op == Op::Loop, height, results, start, fixups: Vec::new(), else_fixup: None });
        }
        Op::If => {
            let Imm::BlockType(bt) = instr.imm else { return Err(NotCovered) };
            let results = lw.block_results(bt)?;
            let j = lw.cond_jump(false)?;
            lw.canonical();
            let at = lw.emit(j);
            let height = lw.height();
            lw.ctrls.push(Ctrl { is_loop: false, height, results, start: 0, fixups: Vec::new(), else_fixup: Some(at) });
        }
        Op::Else => {
            let c = lw.ctrls.last().ok_or(NotCovered)?;
            let (results, height) = (c.results, c.height);
            if lw.height() >= height + results {
                lw.move_results(results, height);
                let at = lw.emit(op(K::Br, 0, 0, 0, 0, pc));
                lw.ctrls.last_mut().ok_or(NotCovered)?.fixups.push(at);
            }
            let here = lw.bind_label();
            let c = lw.ctrls.last_mut().ok_or(NotCovered)?;
            if let Some(e) = c.else_fixup.take() {
                lw.ops[e].c = here;
            }
            lw.stack.truncate(height as usize);
        }
        Op::End => {
            let c = lw.ctrls.pop().ok_or(NotCovered)?;
            if lw.height() >= c.height + c.results {
                lw.move_results(c.results, c.height);
            }
            if lw.ctrls.is_empty() {
                // The function's own end: the fall-through and every branch to the function's label have
                // moved the results home already, so both land on one return of those slots.
                let start = lw.home(c.height);
                let here = lw.bind_label();
                lw.emit(op(K::Return, 0, start, c.results, 0, pc));
                lw.end_block(c, here);
            } else {
                let here = lw.bind_label();
                let (height, results) = (c.height, c.results);
                lw.end_block(c, here);
                lw.stack.truncate(height as usize);
                for _ in 0..results {
                    lw.push(Opnd::Home);
                }
            }
        }
        Op::Br => {
            let Imm::Label(d) = instr.imm else { return Err(NotCovered) };
            let (n, to) = lw.branch_arity(d)?;
            lw.move_results(n, to);
            lw.jump(op(K::Br, 0, 0, 0, 0, pc), d)?;
            after_jump = true;
        }
        Op::BrIf => {
            let Imm::Label(d) = instr.imm else { return Err(NotCovered) };
            let (n, to) = lw.branch_arity(d)?;
            if n == 0 {
                let j = lw.cond_jump(true)?;
                lw.jump(j, d)?;
            } else {
                // The values move only when the branch is taken: skip over the moves when it is not.
                let skip = lw.cond_jump(false)?;
                let at = lw.emit(skip);
                lw.move_results(n, to);
                lw.jump(op(K::Br, 0, 0, 0, 0, pc), d)?;
                let here = lw.bind_label();
                lw.ops[at].c = here;
            }
        }
        Op::Return => {
            let n = lw.ctrls.first().ok_or(NotCovered)?.results;
            lw.move_results(n, 0);
            let start = lw.home(0);
            lw.emit(op(K::Return, 0, start, n, 0, pc));
            after_jump = true;
        }
        Op::Call => {
            let Imm::Func(f) = instr.imm else { return Err(NotCovered) };
            let &(np, nr) = lw.arity.get(f as usize).ok_or(NotCovered)?;
            let top = lw.height();
            let base = top.checked_sub(np).ok_or(NotCovered)?;
            for h in base..top {
                lw.materialize(h);
            }
            let start = lw.home(base);
            lw.emit(op(K::Call, 0, start, np, i64::from(f), pc));
            lw.stack.truncate(base as usize);
            for _ in 0..nr {
                lw.push(Opnd::Home);
            }
        }
        Op::Unreachable => {
            lw.emit(op(K::Unreachable, 0, 0, 0, 0, pc));
            after_jump = true;
        }
        _ => return Err(NotCovered),
    }
    *i += 1;
    if after_jump {
        // Nothing after an unconditional branch runs until the construct's `else` or `end`; the stack there is
        // the construct's own, rebuilt by that `else` / `end`.
        *i = Lowering::skip_dead(ir, *i);
        let h = lw.ctrls.last().map_or(0, |c| c.height);
        lw.stack.truncate(h as usize);
        let r = lw.ctrls.last().map_or(0, |c| c.results);
        // A dead end leaves the results "there" for the `end`'s bookkeeping, without moving anything.
        for _ in 0..r {
            lw.push(Opnd::Home);
        }
    }
    Ok(())
}

/// Run a lowered body to its end. `pc_out` is the op it stopped at, for the trap offset.
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    lw: &Lowered,
    null_free_args: &[Value],
    code: &[super::InstanceData],
    host_funcs: &[super::HostFunc],
    store: &mut Pools,
    inst: usize,
    depth: usize,
    pc_out: &mut usize,
) -> Result<Vec<Value>> {
    let data = code.get(inst).ok_or(Trap::UndefinedFunc)?;
    let n = lw.n_slots as usize;
    let mut slots = store.take_values();
    // The whole frame at once, fallibly (C71, H5): nothing grows while the body runs.
    if slots.capacity() < n && slots.try_reserve_exact(n).is_err() {
        store.give_values(slots);
        return Err(Trap::CallStackExhausted);
    }
    slots.resize(n, 0);
    let na = null_free_args.len().min(n);
    slots[..na].copy_from_slice(&null_free_args[..na]);
    let mem0 = data.maps.mem(0);
    let ops = &lw.ops[..];
    let mut pc = 0usize;
    let r = (|| -> Result<Vec<Value>> {
        loop {
            let o = ops[pc];
            let (a, b, c) = (o.a as usize, o.b as usize, o.c as usize);
            match o.k {
                K::Copy => slots[a] = slots[b],
                K::Const => slots[a] = Value::from(o.x as u64),
                K::Add32 => slots[a] = i32_value(as_i32(slots[b]).wrapping_add(as_i32(slots[c]))),
                K::Add32Imm => slots[a] = i32_value(as_i32(slots[b]).wrapping_add(o.x as i32)),
                K::Sub32 => slots[a] = i32_value(as_i32(slots[b]).wrapping_sub(as_i32(slots[c]))),
                K::Sub32Imm => slots[a] = i32_value(as_i32(slots[b]).wrapping_sub(o.x as i32)),
                K::Add64 => slots[a] = i64_value(as_i64(slots[b]).wrapping_add(as_i64(slots[c]))),
                K::Add64Imm => slots[a] = i64_value(as_i64(slots[b]).wrapping_add(o.x)),
                K::Sub64 => slots[a] = i64_value(as_i64(slots[b]).wrapping_sub(as_i64(slots[c]))),
                K::Sub64Imm => slots[a] = i64_value(as_i64(slots[b]).wrapping_sub(o.x)),
                K::Bin32 => slots[a] = i32_value(bin_i32(o.code, as_i32(slots[b]), as_i32(slots[c]))?),
                K::Bin32Imm => slots[a] = i32_value(bin_i32(o.code, as_i32(slots[b]), o.x as i32)?),
                K::Bin64 => slots[a] = i64_value(bin_i64(o.code, as_i64(slots[b]), as_i64(slots[c]))?),
                K::Bin64Imm => slots[a] = i64_value(bin_i64(o.code, as_i64(slots[b]), o.x)?),
                K::Cmp32 => slots[a] = i32_value(i32::from(cmp_i32(o.code, as_i32(slots[b]), as_i32(slots[c])))),
                K::Cmp32Imm => slots[a] = i32_value(i32::from(cmp_i32(o.code, as_i32(slots[b]), o.x as i32))),
                K::Cmp64 => slots[a] = i32_value(i32::from(cmp_i64(o.code, as_i64(slots[b]), as_i64(slots[c])))),
                K::Cmp64Imm => slots[a] = i32_value(i32::from(cmp_i64(o.code, as_i64(slots[b]), o.x))),
                K::Eqz32 => slots[a] = i32_value(i32::from(as_i32(slots[b]) == 0)),
                K::Eqz64 => slots[a] = i32_value(i32::from(as_i64(slots[b]) == 0)),
                K::ExtendU => slots[a] = i64_value(i64::from(as_i32(slots[b]) as u32)),
                K::ExtendS => slots[a] = i64_value(i64::from(as_i32(slots[b]))),
                K::Wrap => slots[a] = i32_value(as_i64(slots[b]) as i32),
                K::Select => {
                    slots[a] = if as_i32(slots[o.x as usize]) != 0 { slots[b] } else { slots[c] };
                }
                K::Br => {
                    if o.back {
                        store.tick()?;
                    }
                    pc = c;
                    continue;
                }
                K::BrNz | K::BrZ => {
                    if (as_i32(slots[b]) != 0) == (o.k == K::BrNz) {
                        if o.back {
                            store.tick()?;
                        }
                        pc = c;
                        continue;
                    }
                }
                K::BrCmp32 | K::BrCmp32Imm => {
                    let rhs = if o.k == K::BrCmp32 { as_i32(slots[b]) } else { o.x as i32 };
                    if cmp_i32(o.code, as_i32(slots[a]), rhs) {
                        if o.back {
                            store.tick()?;
                        }
                        pc = c;
                        continue;
                    }
                }
                K::BrCmp64 | K::BrCmp64Imm => {
                    let rhs = if o.k == K::BrCmp64 { as_i64(slots[b]) } else { o.x };
                    if cmp_i64(o.code, as_i64(slots[a]), rhs) {
                        if o.back {
                            store.tick()?;
                        }
                        pc = c;
                        continue;
                    }
                }
                K::Load => {
                    let mem = store.memories.get(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { as_i64(slots[b]) as u64 } else { u64::from(as_i32(slots[b]) as u32) };
                    if o.code == 0x28 {
                        let at = mem_at(addr, o.x as u64, 4, mem.bytes.len())?;
                        let mut w = [0u8; 4];
                        w.copy_from_slice(&mem.bytes[at..at + 4]);
                        slots[a] = i32_value(i32::from_le_bytes(w));
                    } else {
                        let at = mem_at(addr, o.x as u64, 8, mem.bytes.len())?;
                        let mut w = [0u8; 8];
                        w.copy_from_slice(&mem.bytes[at..at + 8]);
                        slots[a] = i64_value(i64::from_le_bytes(w));
                    }
                }
                K::Store => {
                    let mem = store.memories.get_mut(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { as_i64(slots[a]) as u64 } else { u64::from(as_i32(slots[a]) as u32) };
                    if o.code == 0x36 {
                        let at = mem_at(addr, o.x as u64, 4, mem.bytes.len())?;
                        mem.bytes[at..at + 4].copy_from_slice(&as_i32(slots[b]).to_le_bytes());
                    } else {
                        let at = mem_at(addr, o.x as u64, 8, mem.bytes.len())?;
                        mem.bytes[at..at + 8].copy_from_slice(&as_i64(slots[b]).to_le_bytes());
                    }
                }
                K::Call => {
                    // A frame waiting on a call is charged what it holds (contract v50).
                    let held = slots.capacity() * core::mem::size_of::<Value>();
                    store.charge_frame(held)?;
                    let r = super::call_function(code, host_funcs, store, inst, o.x as u32, &slots[b..b + c], depth + 1);
                    store.stack_bytes -= held;
                    let results = r?;
                    let nr = results.len();
                    slots[b..b + nr].copy_from_slice(&results);
                    store.give_values(results);
                }
                K::Return => {
                    let mut out = store.take_values();
                    if out.try_reserve(c).is_err() {
                        return Err(Trap::CallStackExhausted);
                    }
                    out.extend_from_slice(&slots[b..b + c]);
                    let _ = lw.n_results;
                    return Ok(out);
                }
                K::Unreachable => return Err(Trap::Unreachable),
            }
            pc += 1;
        }
    })();
    *pc_out = pc;
    store.give_values(slots);
    r
}
