// SPDX-License-Identifier: MIT OR Apache-2.0
//! W16 item 6, phases 0 and 1: a **register machine** for the functions it covers.
//!
//! A covered function is lowered once, at its first call, from the stack IR into [`SOp`]s whose operands are
//! **slots** in one per-frame array: the locals first, then one slot for each operand-stack height
//! (`design-w16-register-machine.md` §4). Every other function runs on [`super::run`] as before; a lowered
//! function calls them, and they call it, through [`super::call_function`], so the two mix freely.
//!
//! **What it covers (phase 1, the core):** i32 / i64 / f32 / f64 locals, results and constants; `block`,
//! `loop` and `if` / `else` with any numeric block type (parameters and multi-value included); `br`, `br_if`,
//! `br_table`, `return`, `call`, `call_indirect`, `drop`, `select`, `nop`, `unreachable`; globals; every load and
//! store, on any memory; and through one generic op ([`K::Fixed`]) every other instruction of the numeric
//! classes (core, sign extension, saturating conversions), `memory.size` / `grow` / `copy` / `fill` / `init`,
//! `data.drop`, the table instructions and `elem.drop`, run by the stack loop's own code ([`super::exec_fixed`])
//! so each keeps one implementation. A body with anything else, or a local or result that is not a number, is
//! not lowered ([`lower`] answers `None`) and runs on [`super::run`]; phase 2 takes the rest.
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
    as_i32, as_i64, bin_i32, bin_i64, cmp_i32, cmp_i64, i32_value, i64_value, mem_at, Ctx, Decoded, Frame, Pools,
    Result, Trap, Value,
};
use crate::module::Module;
use crate::opcode::{BlockType, Imm, Instr, Op};
use crate::types::ValType;

/// No destination: the `a` of an op that writes no slot, so no peephole can mistake it for one.
const NO_SLOT: u32 = u32::MAX;

/// The mark of a save slot's number while a body is lowered (only `K::Copy` carries one); [`lower`] renumbers
/// them above the operand stack's slots at the end.
const SAVE: u32 = 1 << 31;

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
    /// `call_indirect` (the stack IR's instruction at `pc` holds its immediate) through the table index in slot
    /// `a`, with the `c` arguments in slots `b..`; its results land in slots `b..`
    CallIndirect,
    /// jump to `tables[b + min(slot a, c)]`: `c` labels, then the default
    BrTable,
    /// return the `c` values in slots `b..`
    Return,
    /// `a ← memory c [b + x]`, by `code` (the load's opcode, 0x28-0x35); `c` the module's memory index
    Load,
    /// The full-width `i32.load` / `i64.load` on memory 0, apart: the common case, without `Load`'s width
    /// and sign lookups (`a ← memory0[b + x]`)
    LoadI32,
    LoadI64,
    /// `memory c [a + x] ← b`, by `code` (the store's opcode, 0x36-0x3e)
    Store,
    /// `i32.store` / `i64.store` on memory 0 (`memory0[a + x] ← b`)
    StoreI32,
    StoreI64,
    /// `a ← global x` / `global x ← b` (the module's index)
    GlobalGet,
    GlobalSet,
    /// The stack IR's instruction at `pc`, run by [`super::exec_fixed`] on a scratch operand stack: its operands
    /// from slots `b`, `c`, `x` (`code & 0xf` of them), its result, when `code >> 4` is 1, into `a`
    Fixed,
    Unreachable,
}

impl SOp {
    /// The slot this op writes, if it writes one (and nothing else): what a peephole may retarget.
    fn dst(&self) -> Option<u32> {
        match self.k {
            K::Br | K::BrNz | K::BrZ | K::BrCmp32 | K::BrCmp32Imm | K::BrCmp64 | K::BrCmp64Imm | K::Call
            | K::CallIndirect | K::BrTable | K::Return | K::Store | K::StoreI32 | K::StoreI64 | K::GlobalSet
            | K::Unreachable => None,
            K::Fixed if self.code >> 4 == 0 => None,
            _ => Some(self.a),
        }
    }
}

/// A lowered body: its ops, and how many slots a frame of it needs.
pub(super) struct Lowered {
    ops: Box<[SOp]>,
    /// `br_table`'s jump tables, one after another: each entry the op index of a target's stub.
    tables: Box<[u32]>,
    n_slots: u32,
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
    /// The stack height at the construct's start, below its parameters: its results go to the slots from here,
    /// and a `loop`'s parameters too, when a branch goes back to it.
    height: u32,
    params: u32,
    results: u32,
    /// Where a branch to a `loop` jumps.
    start: u32,
    /// Branches to this block's end, to patch when it is reached.
    fixups: Vec<usize>,
    /// An `if`'s branch to its `else` (or its `end`, with no `else`).
    else_fixup: Option<usize>,
    /// An `if` with parameters: the first of the save slots its parameters were copied to, for its `else`.
    saved: Option<u32>,
}

struct Lowering<'m> {
    module: &'m Module,
    arity: &'m [(u32, u32)],
    locals: u32,
    ops: Vec<SOp>,
    tables: Vec<u32>,
    stack: Vec<Opnd>,
    ctrls: Vec<Ctrl>,
    max_height: u32,
    /// Save slots handed out (an `if`'s parameters): numbered from [`SAVE`] while lowering, placed above the
    /// operand stack's slots once its peak height is known.
    saves: u32,
    /// `ops.len()` when a label was last bound: an op at or after it may be reached by a jump, so no peephole
    /// may merge it with the op before.
    label_at: usize,
    pc: u32,
}

/// Why a body is not lowered: the register machine does not cover all of the language yet.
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
            && self.ops[i].dst() == Some(home)
        {
            self.ops[i].a = l;
            self.push_after_set(l, tee);
            return Ok(());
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

    /// A block type's parameter and result counts, when every one is a number.
    fn block_sig(&self, bt: BlockType) -> L<(u32, u32)> {
        match bt {
            BlockType::Empty => Ok((0, 0)),
            BlockType::Value(t) if numeric(&t) => Ok((0, 1)),
            BlockType::TypeIndex(ti) => {
                let ft = self.module.func_sig_ref(ti).ok_or(NotCovered)?;
                if !ft.params.iter().all(numeric) || !ft.results.iter().all(numeric) {
                    return Err(NotCovered);
                }
                Ok((ft.params.len() as u32, ft.results.len() as u32))
            }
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
        Ok((if c.is_loop { c.params } else { c.results }, c.height))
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
        tables: Vec::new(),
        stack: Vec::new(),
        ctrls: Vec::new(),
        max_height: 0,
        saves: 0,
        label_at: 0,
        pc: 0,
    };
    // The function itself is the outermost block: a branch to it returns.
    lw.ctrls.push(Ctrl { is_loop: false, height: 0, params: 0, results: n_results, start: 0, fixups: Vec::new(), else_fixup: None, saved: None });
    let mut i = 0usize;
    while i < ir.len() {
        lw.pc = i as u32;
        if lower_one(&mut lw, ir, &mut i).is_err() {
            return None;
        }
    }
    // The save slots go above the operand stack's: renumber them now that its peak is known.
    let save_base = locals.checked_add(lw.max_height)?;
    let n_slots = save_base.checked_add(lw.saves)?;
    for o in lw.ops.iter_mut().filter(|o| o.k == K::Copy) {
        if o.a & SAVE != 0 {
            o.a = save_base + (o.a & !SAVE);
        }
        if o.b & SAVE != 0 {
            o.b = save_base + (o.b & !SAVE);
        }
    }
    Some(Lowered { ops: lw.ops.into_boxed_slice(), tables: lw.tables.into_boxed_slice(), n_slots })
}

/// A value the register machine holds in a slot: a number (a slot is untyped, as the stack loop's are).
fn numeric(t: &ValType) -> bool {
    matches!(*t, ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64)
}

/// The stack effect of an instruction the generic op ([`K::Fixed`]) runs: `pops | pushes << 4`, or `None`: the
/// numeric classes of the core (`0x45`-`0xc4`, every one a single byte whose `Op` is that byte), sign extension
/// and the saturating conversions, the four memory instructions, the table instructions and the segment ones
/// [`super::exec_fixed`] takes. Anything else is not admitted, so it never reaches `exec_fixed`. Held to the
/// shared definitions' signatures (D1), both ways, by `the_generic_ops_stack_effects_are_the_definitions` (the
/// table instructions' signatures are open there, their index and reference types being the table's; the test
/// pins their counts).
fn fixed_effect(o: Op) -> Option<u8> {
    const UN: u8 = 0x11; // one operand, one result
    const BIN: u8 = 0x12;
    match o {
        Op::MemorySize | Op::TableSize => return Some(0x10),
        Op::MemoryGrow | Op::TableGet => return Some(UN),
        Op::TableGrow => return Some(BIN),
        Op::TableSet => return Some(0x02),
        Op::MemoryCopy | Op::MemoryFill | Op::MemoryInit | Op::TableFill | Op::TableCopy | Op::TableInit => {
            return Some(0x03);
        }
        Op::DataDrop | Op::ElemDrop => return Some(0x00),
        Op::I32TruncSatF32S
        | Op::I32TruncSatF32U
        | Op::I32TruncSatF64S
        | Op::I32TruncSatF64U
        | Op::I64TruncSatF32S
        | Op::I64TruncSatF32U
        | Op::I64TruncSatF64S
        | Op::I64TruncSatF64U => return Some(UN),
        _ => {}
    }
    Some(match o as u16 {
        0x45 | 0x50 => UN,                                                      // eqz
        0x46..=0x4f | 0x51..=0x5a | 0x5b..=0x66 => BIN,                         // compares
        0x67..=0x69 | 0x79..=0x7b | 0x8b..=0x91 | 0x99..=0x9f => UN,            // unary
        0x6a..=0x78 | 0x7c..=0x8a | 0x92..=0x98 | 0xa0..=0xa6 => BIN,           // binary
        0xa7..=0xc4 => UN, // conversions (to 0xbf), sign extension (0xc0-0xc4)
        _ => return None,
    })
}

/// A load's or store's width in bytes, by opcode.
fn access_width(code: u8) -> usize {
    match code {
        0x2c | 0x2d | 0x30 | 0x31 | 0x3a | 0x3c => 1,
        0x2e | 0x2f | 0x32 | 0x33 | 0x3b | 0x3d => 2,
        0x28 | 0x2a | 0x34 | 0x35 | 0x36 | 0x38 | 0x3e => 4,
        _ => 8,
    }
}

/// A loaded value of `w` bytes, `raw` zero-extended, as the load `code` makes it.
fn loaded(code: u8, raw: u64) -> Value {
    match code {
        0x28 => i32_value(raw as u32 as i32),
        0x2a => Value::from(raw as u32),
        0x2c => i32_value(i32::from(raw as u8 as i8)),
        0x2d => i32_value(i32::from(raw as u8)),
        0x2e => i32_value(i32::from(raw as u16 as i16)),
        0x2f => i32_value(i32::from(raw as u16)),
        0x30 => i64_value(i64::from(raw as u8 as i8)),
        0x32 => i64_value(i64::from(raw as u16 as i16)),
        0x34 => i64_value(i64::from(raw as u32 as i32)),
        0x2b => Value::from(raw),
        // 0x29 i64.load and the zero-extending 0x31 / 0x33 / 0x35: the raw bits are the value
        _ => i64_value(raw as i64),
    }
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
        // A float constant is its bits, as the stack loop pushes it (`Value::from(bits)`).
        Op::F32Const => {
            let Imm::F32(bits) = instr.imm else { return Err(NotCovered) };
            lw.push(Opnd::Imm(i64::from(bits)));
        }
        Op::F64Const => {
            let Imm::F64(bits) = instr.imm else { return Err(NotCovered) };
            lw.push(Opnd::Imm(bits as i64));
        }
        Op::GlobalGet => {
            let Imm::Global(g) = instr.imm else { return Err(NotCovered) };
            // Into a fresh slot above every live value, read now: a later `global.set` cannot change it.
            let h = lw.height();
            let dst = lw.home(h);
            lw.emit(op(K::GlobalGet, dst, 0, 0, i64::from(g), pc));
            lw.push(Opnd::Home);
        }
        Op::GlobalSet => {
            let Imm::Global(g) = instr.imm else { return Err(NotCovered) };
            let (h, v) = lw.pop()?;
            let r = lw.reg(h, v);
            lw.emit(op(K::GlobalSet, NO_SLOT, r, 0, i64::from(g), pc));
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
        // Every load (0x28-0x35) and store (0x36-0x3e): a single byte each, whose `Op` is that byte.
        o if (0x28..=0x3e).contains(&(o as u16)) => {
            let Imm::Mem(ma) = instr.imm else { return Err(NotCovered) };
            // The offset's bits: `run` reads them back `as u64`, so a memory64 offset past `i64::MAX` survives.
            let off = ma.offset as i64;
            let code = o as u16 as u8;
            if code <= 0x35 {
                let (h, a) = lw.pop()?;
                let ra = lw.reg(h, a);
                let dst = lw.home(h);
                let k = match (code, ma.memory) {
                    (0x28, 0) => K::LoadI32,
                    (0x29, 0) => K::LoadI64,
                    _ => K::Load,
                };
                let mut o = op(k, dst, ra, ma.memory, off, pc);
                o.code = code;
                lw.emit(o);
                lw.push(Opnd::Home);
            } else {
                let (hv, v) = lw.pop()?;
                let (ha, a) = lw.pop()?;
                let rv = lw.reg(hv, v);
                let ra = lw.reg(ha, a);
                let k = match (code, ma.memory) {
                    (0x36, 0) => K::StoreI32,
                    (0x37, 0) => K::StoreI64,
                    _ => K::Store,
                };
                let mut o = op(k, ra, rv, ma.memory, off, pc);
                o.code = code;
                lw.emit(o);
            }
        }
        Op::Block | Op::Loop => {
            let Imm::BlockType(bt) = instr.imm else { return Err(NotCovered) };
            let (params, results) = lw.block_sig(bt)?;
            // Every value into its home, the parameters included: a branch back to a `loop` puts its parameters
            // in those same slots, so both ways in agree.
            lw.canonical();
            let start = lw.bind_label();
            let height = lw.height().checked_sub(params).ok_or(NotCovered)?;
            let is_loop = instr.op == Op::Loop;
            lw.ctrls.push(Ctrl { is_loop, height, params, results, start, fixups: Vec::new(), else_fixup: None, saved: None });
        }
        Op::If => {
            let Imm::BlockType(bt) = instr.imm else { return Err(NotCovered) };
            let (params, results) = lw.block_sig(bt)?;
            let j = lw.cond_jump(false)?;
            lw.canonical();
            let height = lw.height().checked_sub(params).ok_or(NotCovered)?;
            // With parameters, the `else` arm needs them as they were, and the `then` arm may overwrite their
            // slots: they are copied to save slots here, on both paths, and back at the `else`. (Without an `else`
            // the false path reaches the `end` with them untouched, and there they are the results.)
            let saved = (params != 0).then_some(lw.saves);
            for i in 0..params {
                let from = lw.home(height + i);
                lw.emit(op(K::Copy, SAVE | (lw.saves + i), from, 0, 0, pc));
            }
            lw.saves = lw.saves.checked_add(params).filter(|&s| s < SAVE).ok_or(NotCovered)?;
            let at = lw.emit(j);
            let else_fixup = Some(at);
            lw.ctrls.push(Ctrl { is_loop: false, height, params, results, start: 0, fixups: Vec::new(), else_fixup, saved });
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
            let (params, saved) = (c.params, c.saved);
            lw.stack.truncate(height as usize);
            // The `else` arm starts from the parameters as the `if` found them.
            if let Some(s) = saved {
                for i in 0..params {
                    let to = lw.home(height + i);
                    lw.emit(op(K::Copy, to, SAVE | (s + i), 0, 0, pc));
                    lw.push(Opnd::Home);
                }
            }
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
        Op::BrTable => {
            let Imm::BrTable(bt) = &instr.imm else { return Err(NotCovered) };
            let (hi, idx) = lw.pop()?;
            let ri = lw.reg(hi, idx);
            let (n, _) = lw.branch_arity(bt.default)?;
            let base = u32::try_from(lw.tables.len()).map_err(|_| NotCovered)?;
            let count = u32::try_from(bt.labels.len()).map_err(|_| NotCovered)?;
            lw.emit(op(K::BrTable, ri, base, count, 0, pc));
            // One stub per entry, the default last: the moves that target's arity needs, then the jump. The stack
            // is the same for each (moving does not change it), and each stub is a label of its own.
            for &d in bt.labels.iter().chain(core::iter::once(&bt.default)) {
                let (nd, to) = lw.branch_arity(d)?;
                if nd != n {
                    return Err(NotCovered);
                }
                let stub = lw.bind_label();
                lw.tables.push(stub);
                lw.move_results(n, to);
                lw.jump(op(K::Br, 0, 0, 0, 0, pc), d)?;
            }
            after_jump = true;
        }
        Op::CallIndirect => {
            let Imm::CallIndirect(ci) = &instr.imm else { return Err(NotCovered) };
            let ft = lw.module.func_sig_ref(ci.type_index).ok_or(NotCovered)?;
            let (np, nr) = (ft.params.len() as u32, ft.results.len() as u32);
            let (hi, idx) = lw.pop()?;
            let ri = lw.reg(hi, idx);
            let top = lw.height();
            let base = top.checked_sub(np).ok_or(NotCovered)?;
            for h in base..top {
                lw.materialize(h);
            }
            let start = lw.home(base);
            lw.emit(op(K::CallIndirect, ri, start, np, 0, pc));
            lw.stack.truncate(base as usize);
            for _ in 0..nr {
                lw.push(Opnd::Home);
            }
        }
        Op::Unreachable => {
            lw.emit(op(K::Unreachable, 0, 0, 0, 0, pc));
            after_jump = true;
        }
        o => {
            // The generic op: any other instruction with a fixed stack effect the stack loop's code runs.
            let effect = fixed_effect(o).ok_or(NotCovered)?;
            let (pops, pushes) = (u32::from(effect & 0xf), u32::from(effect >> 4));
            let top = lw.height();
            let base = top.checked_sub(pops).ok_or(NotCovered)?;
            let mut src = [0u32; 3];
            for (k, h) in (base..top).enumerate() {
                let o = lw.stack[h as usize];
                src[k] = lw.reg(h, o);
            }
            lw.stack.truncate(base as usize);
            let dst = if pushes == 1 { lw.home(base) } else { NO_SLOT };
            let mut s = op(K::Fixed, dst, src[0], src[1], i64::from(src[2]), pc);
            s.code = effect;
            lw.emit(s);
            if pushes == 1 {
                lw.push(Opnd::Home);
            }
        }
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
    dec: &Decoded,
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
    let ops = &lw.ops[..];
    let ctx = Ctx { module: &data.module, arity: &data.arity, maps: &data.maps, code, host_funcs, inst };
    let mut pc = 0usize;
    // The generic op's operand stack: a frame of the stack loop's shape, made at its first use (most bodies never
    // need one), its four slots reserved fallibly (C71, H5); `exec_fixed` pops before it pushes, so it never grows.
    let mut scratch: Option<Frame> = None;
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
                K::LoadI32 => {
                    let mem = store.memories.get(data.maps.mem(0)).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { as_i64(slots[b]) as u64 } else { u64::from(as_i32(slots[b]) as u32) };
                    let at = mem_at(addr, o.x as u64, 4, mem.bytes.len())?;
                    let mut w = [0u8; 4];
                    w.copy_from_slice(&mem.bytes[at..at + 4]);
                    slots[a] = i32_value(i32::from_le_bytes(w));
                }
                K::LoadI64 => {
                    let mem = store.memories.get(data.maps.mem(0)).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { as_i64(slots[b]) as u64 } else { u64::from(as_i32(slots[b]) as u32) };
                    let at = mem_at(addr, o.x as u64, 8, mem.bytes.len())?;
                    let mut w = [0u8; 8];
                    w.copy_from_slice(&mem.bytes[at..at + 8]);
                    slots[a] = i64_value(i64::from_le_bytes(w));
                }
                K::StoreI32 => {
                    let mem = store.memories.get_mut(data.maps.mem(0)).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { as_i64(slots[a]) as u64 } else { u64::from(as_i32(slots[a]) as u32) };
                    let at = mem_at(addr, o.x as u64, 4, mem.bytes.len())?;
                    mem.bytes[at..at + 4].copy_from_slice(&as_i32(slots[b]).to_le_bytes());
                }
                K::StoreI64 => {
                    let mem = store.memories.get_mut(data.maps.mem(0)).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { as_i64(slots[a]) as u64 } else { u64::from(as_i32(slots[a]) as u32) };
                    let at = mem_at(addr, o.x as u64, 8, mem.bytes.len())?;
                    mem.bytes[at..at + 8].copy_from_slice(&as_i64(slots[b]).to_le_bytes());
                }
                // The rare and large arms run out of line (`#[cold]`), so the hot arms keep the loop to themselves.
                K::Load => load_any(&o, &mut slots, store, data)?,
                K::Store => store_any(&o, &slots, store, data)?,
                K::GlobalGet => {
                    slots[a] = *store.globals.get(data.maps.global(o.x as u32)).ok_or(Trap::UndefinedGlobal)?;
                }
                K::GlobalSet => {
                    *store.globals.get_mut(data.maps.global(o.x as u32)).ok_or(Trap::UndefinedGlobal)? = slots[b];
                }
                K::BrTable => {
                    let i = as_i32(slots[a]) as u32 as usize;
                    pc = lw.tables[b + i.min(c)] as usize;
                    continue;
                }
                K::Fixed => fixed(&o, &mut slots, &mut scratch, dec, &ctx, store)?,
                K::CallIndirect => call_indirect(&o, &mut slots, dec, &ctx, store, depth)?,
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

/// `K::Load`: any load, on any memory, by its opcode.
#[cold]
#[inline(never)]
fn load_any(o: &SOp, slots: &mut [Value], store: &Pools, data: &super::InstanceData) -> Result<()> {
    let mem = store.memories.get(data.maps.mem(o.c)).ok_or(Trap::NoMemory)?;
    let b = o.b as usize;
    let addr = if mem.is64 { as_i64(slots[b]) as u64 } else { u64::from(as_i32(slots[b]) as u32) };
    let w = access_width(o.code);
    let at = mem_at(addr, o.x as u64, w, mem.bytes.len())?;
    let mut raw = [0u8; 8];
    raw[..w].copy_from_slice(&mem.bytes[at..at + w]);
    slots[o.a as usize] = loaded(o.code, u64::from_le_bytes(raw));
    Ok(())
}

/// `K::Store`: any store, on any memory, by its opcode.
#[cold]
#[inline(never)]
fn store_any(o: &SOp, slots: &[Value], store: &mut Pools, data: &super::InstanceData) -> Result<()> {
    let mem = store.memories.get_mut(data.maps.mem(o.c)).ok_or(Trap::NoMemory)?;
    let a = o.a as usize;
    let addr = if mem.is64 { as_i64(slots[a]) as u64 } else { u64::from(as_i32(slots[a]) as u32) };
    let w = access_width(o.code);
    let at = mem_at(addr, o.x as u64, w, mem.bytes.len())?;
    // Every value's bits sit in the slot's low end (an i32 zero-extended, a float as its bits), so the low `w`
    // bytes are what each store writes.
    mem.bytes[at..at + w].copy_from_slice(&(slots[o.b as usize] as u64).to_le_bytes()[..w]);
    Ok(())
}

/// `K::Fixed`: the stack IR's instruction at `o.pc` on the scratch operand stack (made at its first use).
#[cold]
#[inline(never)]
fn fixed<'d>(
    o: &SOp,
    slots: &mut [Value],
    scratch: &mut Option<Frame<'d>>,
    dec: &'d Decoded,
    ctx: &Ctx,
    store: &mut Pools,
) -> Result<()> {
    let f = match scratch {
        Some(f) => f,
        None => {
            let mut vstack = Vec::new();
            vstack.try_reserve_exact(4).map_err(|_| Trap::CallStackExhausted)?;
            scratch.insert(Frame { body: dec, ir: &dec.ir, locals: Vec::new(), vstack, labels: Vec::new() })
        }
    };
    f.vstack.clear();
    let n = o.code & 0xf;
    if n > 0 {
        f.vstack.push(slots[o.b as usize]);
    }
    if n > 1 {
        f.vstack.push(slots[o.c as usize]);
    }
    if n > 2 {
        f.vstack.push(slots[o.x as usize]);
    }
    let instr = dec.ir.get(o.pc as usize).ok_or(Trap::UnsupportedInstruction)?;
    super::exec_fixed(f, ctx, store, instr)?;
    if o.code >> 4 == 1 {
        slots[o.a as usize] = f.vstack.pop().unwrap_or(0);
    }
    Ok(())
}

/// `K::CallIndirect`: the callee through the table, checked as the stack loop checks it, then called.
#[cold]
#[inline(never)]
fn call_indirect(o: &SOp, slots: &mut Vec<Value>, dec: &Decoded, ctx: &Ctx, store: &mut Pools, depth: usize) -> Result<()> {
    let Some(Imm::CallIndirect(ci)) = dec.ir.get(o.pc as usize).map(|i| &i.imm) else {
        return Err(Trap::UnsupportedInstruction);
    };
    let (b, c) = (o.b as usize, o.c as usize);
    let (owner, f, _) = super::indirect_target(ctx, store, ci, slots[o.a as usize])?;
    // A frame waiting on a call is charged what it holds (contract v50).
    let held = slots.capacity() * core::mem::size_of::<Value>();
    store.charge_frame(held)?;
    let r = super::call_function(ctx.code, ctx.host_funcs, store, owner, f, &slots[b..b + c], depth + 1);
    store.stack_bytes -= held;
    let results = r?;
    let nr = results.len();
    slots[b..b + nr].copy_from_slice(&results);
    store.give_values(results);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The generic op's table ([`fixed_effect`]) against the shared definitions (D1), both ways: every instruction
    /// of the admitted classes and features, with a fixed signature of at most three operands and one result, is
    /// admitted with exactly its signature's counts; and nothing else is admitted.
    #[test]
    fn the_generic_ops_stack_effects_are_the_definitions() {
        let mut admitted = 0;
        for d in crate::definitions::OPCODES {
            let Some(o) = Op::from_text_name(d.name) else { continue };
            let numeric_class = matches!(
                d.class,
                "numeric-binary" | "numeric-compare" | "numeric-convert" | "numeric-test" | "numeric-unary"
            ) && matches!(d.feature, None | Some("signExtension" | "satFloatToInt"));
            let memory = matches!(
                d.name,
                "memory.size" | "memory.grow" | "memory.copy" | "memory.fill" | "memory.init" | "data.drop" | "elem.drop"
            );
            // Open in the definitions (the table's index and reference types vary), fixed in count: the spec's.
            let table = match d.name {
                "table.get" => Some(0x11),
                "table.set" => Some(0x02),
                "table.size" => Some(0x10),
                "table.grow" => Some(0x12),
                "table.fill" | "table.copy" | "table.init" => Some(0x03),
                _ => None,
            };
            let want = match d.signature {
                _ if table.is_some() => {
                    assert!(d.signature.is_none(), "{} has a signature now: take it from there", d.name);
                    table
                }
                Some((ins, outs)) if (numeric_class || memory) && ins.len() <= 3 && outs.len() <= 1 => {
                    Some(ins.len() as u8 | (outs.len() as u8) << 4)
                }
                _ => None,
            };
            assert_eq!(fixed_effect(o), want, "{}", d.name);
            admitted += usize::from(want.is_some());
        }
        assert!(admitted > 100, "only {admitted} admitted");
    }
}
