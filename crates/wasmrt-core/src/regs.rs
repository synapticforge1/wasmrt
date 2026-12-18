// SPDX-License-Identifier: MIT OR Apache-2.0
//! W16 item 6: the **register machine**, the interpreter every function runs on (since 5.2.0; the stack
//! machine it replaced is gone).
//!
//! A function is lowered once, at its first call, from the stack IR into [`SOp`]s whose operands are **slots**
//! in one per-frame array: the locals first, then one slot for each operand-stack height
//! (`design-w16-register-machine.md` §4). Calls go through [`super::call_function`].
//!
//! **What it covers: the whole language.** Control flow (`block`, `loop`, `if`, branches, `br_table`, the
//! `br_on_*` family, calls of every kind and tail calls, `try_table` and the legacy `try` / `catch` /
//! `delegate`, `throw`, `throw_ref`, `rethrow`) is lowered to its own ops; locals, constants, globals and the
//! common loads, stores and arithmetic too. Every other instruction is DATA (it neither branches, calls nor
//! throws) and runs through a generic op ([`K::Fixed`], [`K::Exec`]) on [`super::exec_fixed`], so each keeps one
//! implementation. [`lower`] answers `None` only for a body validation would refuse (a hand-built, unvalidated
//! one), and its call traps.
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
    bin_i32, bin_i64, cmp_i32, cmp_i64, i32_value, i64_value, mem_at, Ctx, Decoded, Exception, Frame,
    Pools, Result, TailCall, Trap, Value, NULL_REF,
};
use crate::module::Module;
use crate::opcode::{BlockType, CatchKind, Imm, Instr, Op};
use crate::types::ValType;

/// A frame's slot (W20 option B): [`Value`] (16 bytes) for any body, `u64` for one whose values are all numbers
/// ([`narrow_fits`]), each held in the low 64 bits as a [`Value`] holds it. The register machine's loop is written
/// once over it; at a boundary (a call, the generic op, an exception) a slot converts to and from a `Value`.
pub(super) trait Slot: Copy + Default + PartialEq + 'static {
    /// `ref.null` (only a 16-byte frame holds one).
    const NULL: Self;
    fn of(v: Value) -> Self;
    fn val(self) -> Value;
    fn bits(self) -> u64;
    fn of_bits(b: u64) -> Self;
    #[inline(always)]
    fn i32(self) -> i32 {
        self.bits() as u32 as i32
    }
    #[inline(always)]
    fn i64(self) -> i64 {
        self.bits() as i64
    }
    #[inline(always)]
    fn of_i32(x: i32) -> Self {
        Self::of_bits(u64::from(x as u32))
    }
    #[inline(always)]
    fn of_i64(x: i64) -> Self {
        Self::of_bits(x as u64)
    }
    /// `dst ← src`, the same length.
    fn put(dst: &mut [Self], src: &[Value]);
    /// Run `f` on these slots as values (a call's arguments).
    fn call_with<R>(s: &[Self], store: &mut Pools, f: impl FnOnce(&mut Pools, &[Value]) -> R) -> R;
    /// The `c` results in slots `b..`, as the values a call returns.
    fn results(slots: &mut Vec<Self>, b: usize, c: usize, store: &mut Pools) -> Vec<Value>;
    fn take(store: &mut Pools) -> Vec<Self>;
    fn give(store: &mut Pools, v: Vec<Self>);
}

impl Slot for Value {
    const NULL: Self = NULL_REF;
    #[inline(always)]
    fn of(v: Value) -> Self {
        v
    }
    #[inline(always)]
    fn val(self) -> Value {
        self
    }
    #[inline(always)]
    fn bits(self) -> u64 {
        self as u64
    }
    #[inline(always)]
    fn of_bits(b: u64) -> Self {
        Value::from(b)
    }
    #[inline(always)]
    fn put(dst: &mut [Self], src: &[Value]) {
        dst.copy_from_slice(src);
    }
    #[inline(always)]
    fn call_with<R>(s: &[Self], store: &mut Pools, f: impl FnOnce(&mut Pools, &[Value]) -> R) -> R {
        f(store, s)
    }
    #[inline(always)]
    fn results(slots: &mut Vec<Self>, b: usize, c: usize, _: &mut Pools) -> Vec<Value> {
        // The frame's own vector carries the results back (W20): no second vector, no allocation.
        slots.copy_within(b..b + c, 0);
        slots.truncate(c);
        core::mem::take(slots)
    }
    #[inline(always)]
    fn take(store: &mut Pools) -> Vec<Self> {
        store.take_values()
    }
    #[inline(always)]
    fn give(store: &mut Pools, v: Vec<Self>) {
        store.give_values(v);
    }
}

impl Slot for u64 {
    // Never held: a narrow body has no reference (`narrow_fits`). The low half of `NULL_REF`, for the arms
    // that name it.
    const NULL: Self = NULL_REF as u64;
    #[inline(always)]
    fn of(v: Value) -> Self {
        v as u64
    }
    #[inline(always)]
    fn val(self) -> Value {
        Value::from(self)
    }
    #[inline(always)]
    fn bits(self) -> u64 {
        self
    }
    #[inline(always)]
    fn of_bits(b: u64) -> Self {
        b
    }
    #[inline(always)]
    fn put(dst: &mut [Self], src: &[Value]) {
        for (d, &v) in dst.iter_mut().zip(src) {
            *d = v as u64;
        }
    }
    #[inline(always)]
    fn call_with<R>(s: &[Self], store: &mut Pools, f: impl FnOnce(&mut Pools, &[Value]) -> R) -> R {
        let mut args = store.take_values();
        args.extend(s.iter().map(|&x| Value::from(x)));
        let r = f(store, &args);
        store.give_values(args);
        r
    }
    #[inline(always)]
    fn results(slots: &mut Vec<Self>, b: usize, c: usize, store: &mut Pools) -> Vec<Value> {
        let mut out = store.take_values();
        out.extend(slots[b..b + c].iter().map(|&x| Value::from(x)));
        out
    }
    #[inline(always)]
    fn take(store: &mut Pools) -> Vec<Self> {
        store.spare_narrow.pop().unwrap_or_default()
    }
    #[inline(always)]
    fn give(store: &mut Pools, mut v: Vec<Self>) {
        if store.spare_narrow.len() < Pools::SPARE_MAX && v.capacity() <= Pools::SPARE_CAP {
            v.clear();
            store.spare_narrow.push(v);
        }
    }
}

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
    /// A rotated loop test ([`rotate_loops`]): spend the iteration when NOT taken too (the `br` it replaced spent
    /// one on every pass).
    exit_tick: bool,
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
    /// Fused pairs (W20, [`fuse`]); the op after one is skipped, and still there for a trap's offset.
    /// `slot x_lo ← b + c` (i32), then `a ← memory0[slot x_lo + x_hi]`
    AddLoadI32,
    AddLoadI64,
    /// `a ← memory0[b + x_lo]`, then `memory0[c + x_hi] ← a`
    LoadStoreI32,
    LoadStoreI64,
    /// `a ← global x` / `global x ← b` (the module's index)
    GlobalGet,
    GlobalSet,
    /// The stack IR's instruction at `pc`, run by [`super::exec_fixed`] on a scratch operand stack: its operands
    /// from slots `b`, `c`, `x` (`code & 0xf` of them), its result, when `code >> 4` is 1, into `a`
    Fixed,
    /// The same for any operand and result count (phase 2): the `c` operands in slots `b..`, the `x` results
    /// written back from slot `b`
    Exec,
    Unreachable,
    /// jump to `c` if slot `b` is null / not null (`br_on_null`, `br_on_non_null`)
    BrNull,
    BrNonNull,
    /// jump to `c` if the reference in slot `a` matches the cast target of the stack IR's `br_on_cast*` at `pc`
    /// (`code` 0), or does not (`code` 1)
    BrCast,
    /// the same for the descriptor casts, the descriptor in slot `b` (null traps)
    BrCastDesc,
    /// `call_ref` through the funcref in slot `a`, the `c` arguments in slots `b..`, results back to `b..`
    CallRef,
    /// The tail calls: function `x`; through the table (the instruction at `pc`) with the index in slot `a`; or
    /// through the funcref in slot `a`; the `c` arguments in slots `b..`
    TailCall,
    TailCallIndirect,
    TailCallRef,
    /// throw tag `x` (the module's index) with the `c` values in slots `b..`
    Throw,
    /// throw the exception the exnref in slot `a` holds
    ThrowRef,
    /// throw again the exception the legacy `try` with catch slot `x` caught
    Rethrow,
    /// A handler's landing pad: when `b` is 1 (a `catch`, not a `catch_all`), the caught exception's `c` values
    /// into slots `a..`; then, when `x` is 1, an exnref to it
    CatchVals,
}

impl SOp {
    /// The slot this op writes, if it writes one (and nothing else): what a peephole may retarget.
    fn dst(&self) -> Option<u32> {
        match self.k {
            K::Br | K::BrNz | K::BrZ | K::BrCmp32 | K::BrCmp32Imm | K::BrCmp64 | K::BrCmp64Imm | K::Call
            | K::CallIndirect | K::BrTable | K::Return | K::Store | K::StoreI32 | K::StoreI64 | K::GlobalSet
            | K::Unreachable | K::Exec | K::BrNull | K::BrNonNull | K::BrCast | K::BrCastDesc | K::CallRef
            | K::TailCall | K::TailCallIndirect | K::TailCallRef | K::Throw | K::ThrowRef | K::Rethrow
            | K::CatchVals => None,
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
    /// The exception handlers (`try_table`s and legacy `try`s), and for each op that can raise an exception
    /// (a call or a throw) inside one, the innermost handler that sees it: `(op index, handler)`, by op index.
    handlers: Box<[Handler]>,
    sites: Box<[(u32, u32)]>,
    /// How many legacy `try`s: each keeps the exception its `catch` caught, for `rethrow`.
    n_caught: u32,
    /// Runs on 8-byte slots (W20 option B, [`narrow_fits`]).
    narrow: bool,
}

/// No handler: an exception raised here leaves the function.
const NO_HANDLER: u32 = u32::MAX;

/// One exception handler, and the one outside it that an exception it does not catch reaches next.
struct Handler {
    kind: HKind,
    parent: u32,
}

enum HKind {
    /// A `try_table`'s clauses, each with the op index of its landing pad (a [`K::CatchVals`], then the branch).
    Table(Vec<(CatchKind, u32, u32)>),
    /// A legacy `try`: its `catch` / `catch_all` clauses (`None` the tag of `catch_all`), each with the op index of
    /// its handler's first op; `caught` its catch slot.
    Legacy { clauses: Vec<(Option<u32>, u32)>, caught: u32 },
    /// A legacy `try ... delegate l`: catches nothing here and hands the exception to handler `l` names.
    Delegate(u32),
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

/// What a construct is, for the exception handlers: which ones catch, and when.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CK {
    Block,
    TryTable,
    /// A legacy `try` in its body: its `catch` clauses apply.
    Try,
    /// A legacy `try` in one of its `catch` blocks: its clauses no longer apply, and `rethrow` may name it.
    Catch,
}

struct Ctrl {
    kind: CK,
    /// The construct's handler, for a `try_table` or a legacy `try`.
    handler: u32,
    /// A legacy `try`'s catch slot.
    caught: u32,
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
    handlers: Vec<Handler>,
    sites: Vec<(u32, u32)>,
    n_caught: u32,
}

/// A construct with no handler of its own.
fn ctrl(is_loop: bool, height: u32, params: u32, results: u32, start: u32) -> Ctrl {
    Ctrl {
        kind: CK::Block,
        handler: NO_HANDLER,
        caught: 0,
        is_loop,
        height,
        params,
        results,
        start,
        fixups: Vec::new(),
        else_fixup: None,
        saved: None,
    }
}

/// Why a body is not lowered: the register machine does not cover all of the language yet.
struct NotCovered;

type L<T> = core::result::Result<T, NotCovered>;

fn op(k: K, a: u32, b: u32, c: u32, x: i64, pc: u32) -> SOp {
    SOp { k, back: false, exit_tick: false, code: 0, a, b, c, x, pc }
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

    /// A block type's parameter and result counts (a slot holds a value of any type).
    fn block_sig(&self, bt: BlockType) -> L<(u32, u32)> {
        match bt {
            BlockType::Empty => Ok((0, 0)),
            BlockType::TypeIndex(ti) => {
                let ft = self.module.func_sig_ref(ti).ok_or(NotCovered)?;
                Ok((ft.params.len() as u32, ft.results.len() as u32))
            }
            // One result: a value type, or a concrete reference carried unresolved.
            _ => Ok((0, 1)),
        }
    }

    /// Move the top `n` values into the slots from height `to`, for a branch or a block's end. A stack with fewer
    /// than `n` (an unvalidated body only) is not lowered.
    fn move_results(&mut self, n: u32, to: u32) -> L<()> {
        let top = self.height();
        if top < n {
            return Err(NotCovered);
        }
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
        Ok(())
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
                    Some(SOp { k, back: false, exit_tick: false, code, a: last.b, b: last.c, c: 0, x: last.x, pc: self.pc })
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
                Op::Block | Op::Loop | Op::If | Op::TryTable | Op::TryLegacy => depth += 1,
                Op::Else | Op::End | Op::CatchLegacy | Op::CatchAll | Op::Delegate if depth == 0 => return i,
                Op::End | Op::Delegate => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        i
    }

    /// The innermost handler that sees an exception raised here: a `try_table`, or a legacy `try` in its body.
    fn active_handler(&self) -> u32 {
        Self::active_from(&self.ctrls)
    }

    fn active_from(ctrls: &[Ctrl]) -> u32 {
        ctrls
            .iter()
            .rev()
            .find(|c| matches!(c.kind, CK::TryTable | CK::Try) && c.handler != NO_HANDLER)
            .map_or(NO_HANDLER, |c| c.handler)
    }

    /// Record op `at`, which can raise an exception, against the handler that sees it.
    fn site(&mut self, at: usize) {
        let h = self.active_handler();
        if h != NO_HANDLER {
            self.sites.push((at as u32, h));
        }
    }

    /// The top `n` values into their homes, for an op that reads them as one run of slots: their first slot.
    fn materialize_top(&mut self, n: u32) -> L<u32> {
        let top = self.height();
        let base = top.checked_sub(n).ok_or(NotCovered)?;
        for h in base..top {
            self.materialize(h);
        }
        Ok(self.home(base))
    }

    /// The slot of the value on top, written to its home first if it is an immediate (a reference never is).
    fn top_slot(&mut self) -> L<u32> {
        let h = self.height().checked_sub(1).ok_or(NotCovered)?;
        if matches!(self.stack[h as usize], Opnd::Imm(_)) {
            self.materialize(h);
        }
        let o = self.stack[h as usize];
        Ok(self.reg(h, o))
    }

    /// A branch to label `d` taken when `skip` (a conditional jump, its target patched here) is NOT: `skip` jumps
    /// over the moves the label's values need and the jump itself.
    fn branch_unless(&mut self, skip: SOp, d: u32) -> L<()> {
        let (n, to) = self.branch_arity(d)?;
        let at = self.emit(skip);
        self.move_results(n, to)?;
        self.jump(op(K::Br, 0, 0, 0, 0, self.pc), d)?;
        let here = self.bind_label();
        self.ops[at].c = here;
        Ok(())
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

/// Lower a body, or `None` for one validation would refuse (its call then traps).
/// `locals` counts the parameters; `local_types` are every local's types, parameters first.
pub(super) fn lower(
    ir: &[Instr],
    module: &Module,
    arity: &[(u32, u32)],
    local_types: &[ValType],
    results: &[ValType],
) -> Option<Lowered> {
    let locals = u32::try_from(local_types.len()).ok()?;
    let n_results = u32::try_from(results.len()).ok()?;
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
        handlers: Vec::new(),
        sites: Vec::new(),
        n_caught: 0,
    };
    // The function itself is the outermost block: a branch to it returns.
    lw.ctrls.push(ctrl(false, 0, 0, n_results, 0));
    let mut i = 0usize;
    while i < ir.len() {
        lw.pc = i as u32;
        if lower_one(&mut lw, ir, &mut i).is_err() {
            return None;
        }
    }
    // A body that did not close its function block (only a hand-built one) ends in no `Return`.
    if !lw.ctrls.is_empty() || lw.ops.last().is_none_or(|o| o.k != K::Return) {
        return None;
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
    rotate_loops(&mut lw.ops);
    fuse(&mut lw.ops, &lw.tables, &lw.handlers);
    let n_ops = lw.ops.len() as u64;
    // Every slot an op names is in the frame, every jump lands on an op and every catch slot exists: proved here
    // once, so running never indexes past them (instantiation does not validate; a hand-built body gets here).
    let fits = lw.ops.iter().all(|o| {
        slot_bound(o) <= u64::from(n_slots)
            && (!is_jump(o.k) || u64::from(o.c) < n_ops)
            && (o.k != K::Rethrow || (o.x as u64) < u64::from(lw.n_caught))
            && (o.k != K::BrTable || u64::from(o.b) + u64::from(o.c) < lw.tables.len() as u64)
    }) && lw.tables.iter().all(|&t| u64::from(t) < n_ops)
        && lw.handlers.iter().all(|h| match &h.kind {
            HKind::Table(cl) => cl.iter().all(|c| u64::from(c.2) < n_ops),
            HKind::Legacy { clauses, caught } => clauses.iter().all(|c| u64::from(c.1) < n_ops) && *caught < lw.n_caught,
            HKind::Delegate(_) => true,
        });
    if !fits {
        return None;
    }
    Some(Lowered {
        ops: lw.ops.into_boxed_slice(),
        tables: lw.tables.into_boxed_slice(),
        n_slots,
        handlers: lw.handlers.into_boxed_slice(),
        sites: lw.sites.into_boxed_slice(),
        n_caught: lw.n_caught,
        narrow: narrow_fits(ir, module, local_types, results),
    })
}

/// W20 option B: whether a body runs on 8-byte slots. Only when every value it can hold is a number (`i32`,
/// `i64`, `f32`, `f64`), each kept in the low 64 bits of a [`Value`]: its params, locals and results are numbers,
/// and every instruction is one that takes and makes only numbers, every type it names (a block's, a callee's,
/// a global's) numbers too. A reference (above 64 bits for a host or extern one), a `v128` or an exception never
/// reaches such a frame. Anything else, or anything this check does not know, runs on the 16-byte slots.
fn narrow_fits(ir: &[Instr], module: &Module, local_types: &[ValType], results: &[ValType]) -> bool {
    let num = |t: &ValType| matches!(*t, ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64);
    let sig = |ft: &crate::module::FuncType| ft.params.iter().all(num) && ft.results.iter().all(num);
    let func = |f: u32| module.func_type(f).is_some_and(|ft| sig(&ft));
    let ty = |t: u32| module.func_sig_ref(t).is_some_and(sig);
    let global = |g: u32| {
        let imported = module.imports.iter().filter_map(|i| match &i.ty {
            crate::module::Extern::Global(gt) => Some(gt),
            _ => None,
        });
        imported.chain(module.globals.iter()).nth(g as usize).is_some_and(|gt| num(&gt.content))
    };
    if !local_types.iter().all(num) || !results.iter().all(num) {
        return false;
    }
    ir.iter().all(|instr| {
        let w = instr.op as u16;
        match (instr.op, &instr.imm) {
            (Op::Block | Op::Loop | Op::If, Imm::BlockType(bt)) => match *bt {
                BlockType::Empty => true,
                BlockType::Value(t) => num(&t),
                BlockType::TypeIndex(t) => ty(t),
                _ => false,
            },
            (Op::Call | Op::ReturnCall, &Imm::Func(f)) => func(f),
            (Op::CallIndirect | Op::ReturnCallIndirect, Imm::CallIndirect(ci)) => ty(ci.type_index),
            (Op::GlobalGet | Op::GlobalSet, &Imm::Global(g)) => global(g),
            (Op::Unreachable | Op::Nop | Op::Else | Op::End | Op::Br | Op::BrIf | Op::BrTable | Op::Return, _) => true,
            (Op::Drop | Op::Select | Op::LocalGet | Op::LocalSet | Op::LocalTee, _) => true,
            (Op::MemoryInit | Op::DataDrop | Op::MemoryCopy | Op::MemoryFill, _) => true,
            // Loads, stores, `memory.size` / `grow`, the constants and every numeric op (0x28-0xc4); the
            // wide arithmetic and the saturating truncations.
            _ => (0x28..=0xc4).contains(&w) || (0x129..=0x134).contains(&w),
        }
    })
}

/// Loop rotation (W20): a `br` back to a loop whose first op is its exit test, `br_if $out (cond)`, with the exit
/// landing just after the `br`, becomes that test inverted, jumping into the body and falling through to the exit.
/// One dispatch fewer per iteration. Ops are rewritten in place, never moved, so every index (jumps, handlers,
/// sites) still holds; the `pc` stays the `br`'s, and the iteration is spent on both outcomes, as the `br` spent
/// it on every pass. A jump elsewhere into the old `br` still means "test, then body or exit".
fn rotate_loops(ops: &mut [SOp]) {
    for i in 0..ops.len() {
        let o = ops[i];
        if o.k != K::Br || !o.back {
            continue;
        }
        let Some(&t) = ops.get(o.c as usize) else { continue };
        if t.back || t.c as usize != i + 1 {
            continue;
        }
        let (k, code) = match t.k {
            K::BrNz => (K::BrZ, t.code),
            K::BrZ => (K::BrNz, t.code),
            K::BrCmp32 | K::BrCmp32Imm | K::BrCmp64 | K::BrCmp64Imm => (t.k, invert(t.code)),
            _ => continue,
        };
        ops[i] = SOp { k, back: true, exit_tick: true, code, c: o.c + 1, pc: o.pc, ..t };
    }
}

/// Superinstructions (W20): two adjacent ops become one when nothing jumps to the second, which stays in place
/// (every index holds) and is skipped. Every slot the pair wrote is still written, so no liveness is needed.
/// `add` then a load from the sum; a load then a store of the loaded value. Offsets that do not fit 32 bits
/// (memory64) are left alone.
fn fuse(ops: &mut [SOp], tables: &[u32], handlers: &[Handler]) {
    let mut target = alloc::vec![false; ops.len() + 1];
    let mut mark = |t: u32| {
        if let Some(m) = target.get_mut(t as usize) {
            *m = true;
        }
    };
    for o in ops.iter().filter(|o| is_jump(o.k)) {
        mark(o.c);
    }
    tables.iter().for_each(|&t| mark(t));
    for h in handlers {
        match &h.kind {
            HKind::Table(cl) => cl.iter().for_each(|c| mark(c.2)),
            HKind::Legacy { clauses, .. } => clauses.iter().for_each(|c| mark(c.1)),
            HKind::Delegate(_) => {}
        }
    }
    let small = |x: i64| u32::try_from(x).is_ok();
    let mut i = 0;
    while i + 1 < ops.len() {
        let (p, q) = (ops[i], ops[i + 1]);
        let fused = if target[i + 1] {
            None
        } else {
            match (p.k, q.k) {
                (K::Add32, K::LoadI32 | K::LoadI64) if q.b == p.a && small(q.x) => {
                    let k = if q.k == K::LoadI32 { K::AddLoadI32 } else { K::AddLoadI64 };
                    Some(SOp { k, a: q.a, b: p.b, c: p.c, x: i64::from(p.a) | (q.x << 32), ..p })
                }
                (K::LoadI32, K::StoreI32) | (K::LoadI64, K::StoreI64) if q.b == p.a && small(p.x) && small(q.x) => {
                    let k = if p.k == K::LoadI32 { K::LoadStoreI32 } else { K::LoadStoreI64 };
                    Some(SOp { k, a: p.a, b: p.b, c: q.a, x: p.x | (q.x << 32), ..p })
                }
                _ => None,
            }
        };
        if let Some(f) = fused {
            ops[i] = f;
            i += 2;
        } else {
            i += 1;
        }
    }
}

/// Whether an op's `c` is a jump target.
fn is_jump(k: K) -> bool {
    matches!(
        k,
        K::Br | K::BrNz | K::BrZ | K::BrCmp32 | K::BrCmp32Imm | K::BrCmp64 | K::BrCmp64Imm | K::BrNull | K::BrNonNull
            | K::BrCast | K::BrCastDesc
    )
}

/// One past the highest slot op `o` reads or writes (a call's results are checked when they arrive: their count
/// is the callee's).
fn slot_bound(o: &SOp) -> u64 {
    let (a, b, c, x) = (u64::from(o.a), u64::from(o.b), u64::from(o.c), o.x as u64);
    let one = |s: u64| s + 1;
    match o.k {
        K::Br | K::Unreachable | K::Rethrow => 0,
        K::Const | K::GlobalGet => one(a),
        K::GlobalSet | K::BrNz | K::BrZ | K::BrNull | K::BrNonNull => one(b),
        K::BrCmp32Imm | K::BrCmp64Imm | K::BrCast | K::ThrowRef | K::BrTable => one(a),
        K::BrCmp32 | K::BrCmp64 | K::BrCastDesc => one(a).max(one(b)),
        K::Copy | K::Add32Imm | K::Sub32Imm | K::Add64Imm | K::Sub64Imm | K::Bin32Imm | K::Bin64Imm | K::Cmp32Imm
        | K::Cmp64Imm | K::Eqz32 | K::Eqz64 | K::ExtendU | K::ExtendS | K::Wrap | K::Load | K::LoadI32 | K::LoadI64
        | K::Store | K::StoreI32 | K::StoreI64 => one(a).max(one(b)),
        K::Add32 | K::Sub32 | K::Add64 | K::Sub64 | K::Bin32 | K::Bin64 | K::Cmp32 | K::Cmp64 => {
            one(a).max(one(b)).max(one(c))
        }
        K::Select => one(a).max(one(b)).max(one(c)).max(one(x)),
        K::AddLoadI32 | K::AddLoadI64 => one(a).max(one(b)).max(one(c)).max(one(x & 0xffff_ffff)),
        K::LoadStoreI32 | K::LoadStoreI64 => one(a).max(one(b)).max(one(c)),
        K::Fixed => {
            let n = o.code & 0xf;
            let mut m = if o.code >> 4 == 1 { one(a) } else { 0 };
            if n > 0 {
                m = m.max(one(b));
            }
            if n > 1 {
                m = m.max(one(c));
            }
            if n > 2 {
                m = m.max(one(x));
            }
            m
        }
        K::Exec => b + c.max(x),
        K::Call | K::Return | K::TailCall | K::Throw => b + c,
        K::CallIndirect | K::CallRef | K::TailCallIndirect | K::TailCallRef => one(a).max(b + c),
        K::CatchVals => a + c + x,
    }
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

/// The stack effect `(pops, pushes)` of a data instruction the generic ops run ([`super::exec_fixed`]), or `None`
/// for anything else (control flow, which the lowering does itself). [`fixed_effect`]'s classes, then wide
/// arithmetic, references, i31, GC objects and casts (their counts from the types they name), SIMD (the
/// validator's own table, [`crate::validate::simd_sig`]) and atomics. Held to the shared definitions (D1) by
/// `every_data_instructions_effect_is_its_signature`.
fn effect(instr: &Instr, module: &Module) -> Option<(u32, u32)> {
    if let Some(e) = fixed_effect(instr.op) {
        return Some((u32::from(e & 0xf), u32::from(e >> 4)));
    }
    Some(match instr.op {
        Op::I64Add128 | Op::I64Sub128 => (4, 2),
        Op::I64MulWideS | Op::I64MulWideU => (2, 2),
        Op::RefNull | Op::RefFunc | Op::StructNewDefault => (0, 1),
        Op::RefIsNull
        | Op::RefAsNonNull
        | Op::AnyConvertExtern
        | Op::ExternConvertAny
        | Op::RefI31
        | Op::I31GetS
        | Op::I31GetU
        | Op::RefGetDesc
        | Op::StructNewDefaultDesc
        | Op::StructGet
        | Op::StructGetS
        | Op::StructGetU
        | Op::ArrayNewDefault
        | Op::ArrayLen
        | Op::RefTest
        | Op::RefCastOp => (1, 1),
        Op::RefEq
        | Op::ArrayNew
        | Op::ArrayNewData
        | Op::ArrayNewElem
        | Op::ArrayGet
        | Op::ArrayGetS
        | Op::ArrayGetU
        | Op::RefCastDescEq => (2, 1),
        Op::StructSet => (2, 0),
        Op::ArraySet => (3, 0),
        Op::ArrayFill | Op::ArrayInitData | Op::ArrayInitElem => (4, 0),
        Op::ArrayCopy => (5, 0),
        Op::StructNew | Op::StructNewDesc => {
            let Imm::GcType(ti) = instr.imm else { return None };
            let n = u32::try_from(module.struct_fields(ti)?.len()).ok()?;
            (n.checked_add(u32::from(instr.op == Op::StructNewDesc))?, 1)
        }
        Op::ArrayNewFixed => {
            let Imm::GcTypeN { n, .. } = instr.imm else { return None };
            (n, 1)
        }
        Op::Simd => {
            let Imm::Simd(s) = &instr.imm else { return None };
            let sg = crate::validate::simd_sig(s.sub);
            (sg.pop.len() as u32, sg.push.len() as u32)
        }
        Op::Atomic => {
            let Imm::Atomic(a) = &instr.imm else { return None };
            match a.sub {
                0x03 => (0, 0),         // atomic.fence
                0x00 => (2, 1),         // notify
                0x01 | 0x02 => (3, 1),  // wait32 / wait64
                0x10..=0x16 => (1, 1),  // loads
                0x17..=0x1d => (2, 0),  // stores
                0x1e..=0x47 => (2, 1),  // read-modify-write
                0x48..=0x4e => (3, 1),  // cmpxchg
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// How many values tag `t`'s exceptions carry.
fn tag_params(module: &Module, t: u32) -> L<u32> {
    let ft = module.tag_type(t).ok_or(NotCovered)?;
    u32::try_from(ft.params.len()).map_err(|_| NotCovered)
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
        // A local past the function's (an unvalidated body only) would name an operand slot.
        Op::LocalGet => {
            let Imm::Local(l) = instr.imm else { return Err(NotCovered) };
            if l >= lw.locals {
                return Err(NotCovered);
            }
            lw.push(Opnd::Local(l));
        }
        Op::LocalSet | Op::LocalTee => {
            let Imm::Local(l) = instr.imm else { return Err(NotCovered) };
            if l >= lw.locals {
                return Err(NotCovered);
            }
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
        // A float constant is its bits (`Value::from(bits)`).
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
            lw.ctrls.push(ctrl(is_loop, height, params, results, start));
        }
        // A `try_table` is a block whose clauses each get a landing pad, out of line before its body (a jump over
        // them on the way in): the exception's values (and its exnref) into the clause label's slots, then the
        // branch to it. The labels count from the scope outside the `try_table`, so the pads are made before
        // its own construct is pushed.
        Op::TryTable => {
            let Imm::TryTable(tt) = &instr.imm else { return Err(NotCovered) };
            let (params, results) = lw.block_sig(tt.block_type)?;
            lw.canonical();
            let over = lw.emit(op(K::Br, 0, 0, 0, 0, pc));
            let mut clauses = Vec::new();
            for c in &tt.catches {
                let (n, to) = lw.branch_arity(c.label)?;
                let vals = match c.kind {
                    CatchKind::Catch | CatchKind::CatchRef => tag_params(lw.module, c.tag)?,
                    CatchKind::CatchAll | CatchKind::CatchAllRef => 0,
                };
                let with_ref = u32::from(matches!(c.kind, CatchKind::CatchRef | CatchKind::CatchAllRef));
                if vals + with_ref != n {
                    return Err(NotCovered);
                }
                let pad = lw.bind_label();
                let dst = lw.home(to);
                let takes = u32::from(matches!(c.kind, CatchKind::Catch | CatchKind::CatchRef));
                lw.emit(op(K::CatchVals, dst, takes, vals, i64::from(with_ref), pc));
                lw.jump(op(K::Br, 0, 0, 0, 0, pc), c.label)?;
                clauses.push((c.kind, c.tag, pad));
            }
            let start = lw.bind_label();
            lw.ops[over].c = start;
            let height = lw.height().checked_sub(params).ok_or(NotCovered)?;
            let parent = lw.active_handler();
            let handler = lw.handlers.len() as u32;
            lw.handlers.push(Handler { kind: HKind::Table(clauses), parent });
            let mut c = ctrl(false, height, params, results, start);
            c.kind = CK::TryTable;
            c.handler = handler;
            lw.ctrls.push(c);
        }
        // A legacy `try`: a block whose handler's clauses are filled in as its `catch`es are lowered (each one's
        // first op), or that `delegate` turns into a hand-on.
        Op::TryLegacy => {
            let Imm::BlockType(bt) = instr.imm else { return Err(NotCovered) };
            let (params, results) = lw.block_sig(bt)?;
            lw.canonical();
            let start = lw.bind_label();
            let height = lw.height().checked_sub(params).ok_or(NotCovered)?;
            let parent = lw.active_handler();
            let handler = lw.handlers.len() as u32;
            let caught = lw.n_caught;
            lw.n_caught = lw.n_caught.checked_add(1).ok_or(NotCovered)?;
            lw.handlers.push(Handler { kind: HKind::Legacy { clauses: Vec::new(), caught }, parent });
            let mut c = ctrl(false, height, params, results, start);
            c.kind = CK::Try;
            c.handler = handler;
            c.caught = caught;
            lw.ctrls.push(c);
        }
        // The end of the body or of the previous `catch` block, as an `else` is, then this clause's handler: the
        // caught values in the slots the `catch` block starts from.
        Op::CatchLegacy | Op::CatchAll => {
            let c = lw.ctrls.last().ok_or(NotCovered)?;
            if !matches!(c.kind, CK::Try | CK::Catch) {
                return Err(NotCovered);
            }
            let (results, height, handler) = (c.results, c.height, c.handler);
            if lw.height() >= height + results {
                lw.move_results(results, height)?;
                let at = lw.emit(op(K::Br, 0, 0, 0, 0, pc));
                lw.ctrls.last_mut().ok_or(NotCovered)?.fixups.push(at);
            }
            let tag = match instr.imm {
                Imm::Tag(t) if instr.op == Op::CatchLegacy => Some(t),
                _ if instr.op == Op::CatchAll => None,
                _ => return Err(NotCovered),
            };
            let vals = match tag {
                Some(t) => tag_params(lw.module, t)?,
                None => 0,
            };
            let pad = lw.bind_label();
            match &mut lw.handlers.get_mut(handler as usize).ok_or(NotCovered)?.kind {
                HKind::Legacy { clauses, .. } => clauses.push((tag, pad)),
                _ => return Err(NotCovered),
            }
            lw.ctrls.last_mut().ok_or(NotCovered)?.kind = CK::Catch;
            lw.stack.truncate(height as usize);
            let dst = lw.home(height);
            lw.emit(op(K::CatchVals, dst, u32::from(tag.is_some()), vals, 0, pc));
            for _ in 0..vals {
                lw.push(Opnd::Home);
            }
        }
        // `try ... delegate l`: ends the `try` as `end` does, and its handler becomes a hand-on to the innermost
        // handler at or outside label `l` (counted from outside the `try`) that still catches.
        Op::Delegate => {
            let Imm::Label(l) = instr.imm else { return Err(NotCovered) };
            let c = lw.ctrls.pop().ok_or(NotCovered)?;
            if c.kind != CK::Try || lw.ctrls.is_empty() {
                return Err(NotCovered);
            }
            if lw.height() >= c.height + c.results {
                lw.move_results(c.results, c.height)?;
            }
            let here = lw.bind_label();
            let (height, results, handler) = (c.height, c.results, c.handler);
            lw.end_block(c, here);
            lw.stack.truncate(height as usize);
            for _ in 0..results {
                lw.push(Opnd::Home);
            }
            let next = match lw.ctrls.len().checked_sub(l as usize) {
                Some(n) => Lowering::active_from(&lw.ctrls[..n]),
                None => NO_HANDLER,
            };
            lw.handlers.get_mut(handler as usize).ok_or(NotCovered)?.kind = HKind::Delegate(next);
        }
        Op::Throw => {
            let Imm::Tag(t) = instr.imm else { return Err(NotCovered) };
            let n = tag_params(lw.module, t)?;
            let start = lw.materialize_top(n)?;
            let at = lw.emit(op(K::Throw, 0, start, n, i64::from(t), pc));
            lw.site(at);
            after_jump = true;
        }
        Op::ThrowRef => {
            let (h, r) = lw.pop()?;
            let rr = lw.reg(h, r);
            let at = lw.emit(op(K::ThrowRef, rr, 0, 0, 0, pc));
            lw.site(at);
            after_jump = true;
        }
        Op::Rethrow => {
            let Imm::Label(n) = instr.imm else { return Err(NotCovered) };
            let t = lw.ctrls.len().checked_sub(1 + n as usize).ok_or(NotCovered)?;
            if lw.ctrls[t].kind != CK::Catch {
                return Err(NotCovered);
            }
            let caught = lw.ctrls[t].caught;
            let at = lw.emit(op(K::Rethrow, 0, 0, 0, i64::from(caught), pc));
            lw.site(at);
            after_jump = true;
        }
        // `br_on_null l`: to `l` without the reference when it is null, on with it when it is not.
        Op::BrOnNull => {
            let Imm::Label(d) = instr.imm else { return Err(NotCovered) };
            let r = lw.top_slot()?;
            let (_, v) = lw.pop()?;
            lw.branch_unless(op(K::BrNonNull, 0, r, 0, 0, pc), d)?;
            lw.push(v);
        }
        // `br_on_non_null l`: to `l` with the reference when it is not null; on without it when it is.
        Op::BrOnNonNull => {
            let Imm::Label(d) = instr.imm else { return Err(NotCovered) };
            let r = lw.top_slot()?;
            lw.branch_unless(op(K::BrNull, 0, r, 0, 0, pc), d)?;
            lw.pop()?;
        }
        // The cast branches: the value stays on both paths; the descriptor forms pop the descriptor first.
        Op::BrOnCast | Op::BrOnCastFail | Op::BrOnCastDescEq | Op::BrOnCastDescEqFail => {
            let Imm::BrCast(bc) = &instr.imm else { return Err(NotCovered) };
            let d = bc.label;
            let desc = matches!(instr.op, Op::BrOnCastDescEq | Op::BrOnCastDescEqFail);
            let rd = if desc {
                let (h, v) = lw.pop()?;
                lw.reg(h, v)
            } else {
                0
            };
            let rv = lw.top_slot()?;
            // The skip is taken when the branch is not: on a failed match for the plain forms, a match for `_fail`.
            let skip_on_match = matches!(instr.op, Op::BrOnCastFail | Op::BrOnCastDescEqFail);
            let mut s = op(if desc { K::BrCastDesc } else { K::BrCast }, rv, rd, 0, 0, pc);
            s.code = u8::from(!skip_on_match);
            lw.branch_unless(s, d)?;
        }
        Op::CallRef | Op::ReturnCallRef => {
            let Imm::Func(ti) = instr.imm else { return Err(NotCovered) };
            let ft = lw.module.func_sig_ref(ti).ok_or(NotCovered)?;
            let (np, nr) = (ft.params.len() as u32, ft.results.len() as u32);
            let (hr, r) = lw.pop()?;
            let rr = lw.reg(hr, r);
            let start = lw.materialize_top(np)?;
            if instr.op == Op::ReturnCallRef {
                lw.emit(op(K::TailCallRef, rr, start, np, 0, pc));
                after_jump = true;
            } else {
                let at = lw.emit(op(K::CallRef, rr, start, np, 0, pc));
                lw.site(at);
                let base = lw.height() - np;
                lw.stack.truncate(base as usize);
                for _ in 0..nr {
                    lw.push(Opnd::Home);
                }
            }
        }
        Op::ReturnCall => {
            let Imm::Func(f) = instr.imm else { return Err(NotCovered) };
            let &(np, _) = lw.arity.get(f as usize).ok_or(NotCovered)?;
            let start = lw.materialize_top(np)?;
            lw.emit(op(K::TailCall, 0, start, np, i64::from(f), pc));
            after_jump = true;
        }
        Op::ReturnCallIndirect => {
            let Imm::CallIndirect(ci) = &instr.imm else { return Err(NotCovered) };
            let np = lw.module.func_sig_ref(ci.type_index).ok_or(NotCovered)?.params.len() as u32;
            let (hi, idx) = lw.pop()?;
            let ri = lw.reg(hi, idx);
            let start = lw.materialize_top(np)?;
            lw.emit(op(K::TailCallIndirect, ri, start, np, 0, pc));
            after_jump = true;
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
            let mut c = ctrl(false, height, params, results, 0);
            c.else_fixup = Some(at);
            c.saved = saved;
            lw.ctrls.push(c);
        }
        Op::Else => {
            let c = lw.ctrls.last().ok_or(NotCovered)?;
            let (results, height) = (c.results, c.height);
            if lw.height() >= height + results {
                lw.move_results(results, height)?;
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
                lw.move_results(c.results, c.height)?;
            }
            if lw.ctrls.is_empty() {
                // The function's own end, which must be the body's last instruction (it is, but in a hand-built
                // body): the fall-through and every branch to the function's label have moved the results home
                // already, so both land on one return of those slots.
                if *i + 1 != ir.len() {
                    return Err(NotCovered);
                }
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
            lw.move_results(n, to)?;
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
                lw.move_results(n, to)?;
                lw.jump(op(K::Br, 0, 0, 0, 0, pc), d)?;
                let here = lw.bind_label();
                lw.ops[at].c = here;
            }
        }
        Op::Return => {
            let n = lw.ctrls.first().ok_or(NotCovered)?.results;
            lw.move_results(n, 0)?;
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
            let at = lw.emit(op(K::Call, 0, start, np, i64::from(f), pc));
            lw.site(at);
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
                lw.move_results(n, to)?;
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
            let at = lw.emit(op(K::CallIndirect, ri, start, np, 0, pc));
            lw.site(at);
            lw.stack.truncate(base as usize);
            for _ in 0..nr {
                lw.push(Opnd::Home);
            }
        }
        Op::Unreachable => {
            lw.emit(op(K::Unreachable, 0, 0, 0, 0, pc));
            after_jump = true;
        }
        _ => {
            // The generic ops: any other instruction, a data one, run by one shared implementation
            // ([`super::exec_fixed`]). Up to three operands and one result read and write their slots where they
            // are; more go through one run of slots.
            let (pops, pushes) = effect(instr, lw.module).ok_or(NotCovered)?;
            let top = lw.height();
            let base = top.checked_sub(pops).ok_or(NotCovered)?;
            if pops > 3 || pushes > 1 {
                let start = lw.materialize_top(pops)?;
                lw.stack.truncate(base as usize);
                lw.emit(op(K::Exec, NO_SLOT, start, pops, i64::from(pushes), pc));
                for _ in 0..pushes {
                    lw.push(Opnd::Home);
                }
                *i += 1;
                return Ok(());
            }
            let effect = (pops | pushes << 4) as u8;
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

/// Run a lowered body to its end. `pc_out` is the op it stopped at, for the trap offset. `null_locals` are the
/// declared locals whose default is `ref.null`. A tail call ends the body with its callee in `tail_out` (and no
/// results): [`super::call_function`] runs it in this frame's place.
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    dec: &Decoded,
    lw: &Lowered,
    args: &[Value],
    null_locals: &[u32],
    code: &[super::InstanceData],
    host_funcs: &[super::HostFunc],
    store: &mut Pools,
    inst: usize,
    depth: usize,
    pc_out: &mut usize,
    tail_out: &mut Option<TailCall>,
) -> Result<Vec<Value>> {
    // W20 option B: a body whose values are all numbers runs on 8-byte slots ([`narrow_fits`]); the loop is the
    // same code, compiled for each width.
    if lw.narrow {
        run_s::<u64>(dec, lw, args, null_locals, code, host_funcs, store, inst, depth, pc_out, tail_out)
    } else {
        run_s::<Value>(dec, lw, args, null_locals, code, host_funcs, store, inst, depth, pc_out, tail_out)
    }
}

#[allow(clippy::too_many_arguments)]
fn run_s<S: Slot>(
    dec: &Decoded,
    lw: &Lowered,
    args: &[Value],
    null_locals: &[u32],
    code: &[super::InstanceData],
    host_funcs: &[super::HostFunc],
    store: &mut Pools,
    inst: usize,
    depth: usize,
    pc_out: &mut usize,
    tail_out: &mut Option<TailCall>,
) -> Result<Vec<Value>> {
    let data = code.get(inst).ok_or(Trap::UndefinedFunc)?;
    let n = lw.n_slots as usize;
    let mut slots = S::take(store);
    // The whole frame at once, fallibly (C71, H5): nothing grows while the body runs.
    if slots.capacity() < n && slots.try_reserve_exact(n).is_err() {
        S::give(store, slots);
        return Err(Trap::CallStackExhausted);
    }
    slots.resize(n, S::default());
    let na = args.len().min(n);
    for (s, &v) in slots[..na].iter_mut().zip(args) {
        *s = S::of(v);
    }
    // A reference local defaults to `ref.null`, not zero (zero is GC heap object 0). A narrow body has none.
    for &i in null_locals {
        if let Some(s) = slots.get_mut(i as usize) {
            *s = S::NULL;
        }
    }
    let ops = &lw.ops[..];
    let ctx = Ctx { module: &data.module, maps: &data.maps, code, host_funcs, inst };
    let mut pc = 0usize;
    // Memory 0's store slot, looked up once (W20): the instance's maps do not change while it runs.
    let mem0 = data.maps.mem(0);
    // The generic op's operand stack, made at its first use (most bodies never need one), its room reserved
    // fallibly (C71, H5); `exec_fixed` pops before it pushes, so it never grows.
    let mut scratch: Option<Frame> = None;
    // The exception a landing pad is about to take, and the one each legacy `try` caught (for `rethrow`).
    let mut pending: Option<Exception> = None;
    let mut caught: Vec<Option<Exception>> = Vec::new();
    let r = (|| -> Result<Vec<Value>> {
        loop {
            let o = ops[pc];
            let (a, b, c) = (o.a as usize, o.b as usize, o.c as usize);
            match o.k {
                K::Copy => slots[a] = slots[b],
                K::Const => slots[a] = S::of_bits(o.x as u64),
                K::Add32 => slots[a] = S::of_i32(slots[b].i32().wrapping_add(slots[c].i32())),
                K::Add32Imm => slots[a] = S::of_i32(slots[b].i32().wrapping_add(o.x as i32)),
                K::Sub32 => slots[a] = S::of_i32(slots[b].i32().wrapping_sub(slots[c].i32())),
                K::Sub32Imm => slots[a] = S::of_i32(slots[b].i32().wrapping_sub(o.x as i32)),
                K::Add64 => slots[a] = S::of_i64(slots[b].i64().wrapping_add(slots[c].i64())),
                K::Add64Imm => slots[a] = S::of_i64(slots[b].i64().wrapping_add(o.x)),
                K::Sub64 => slots[a] = S::of_i64(slots[b].i64().wrapping_sub(slots[c].i64())),
                K::Sub64Imm => slots[a] = S::of_i64(slots[b].i64().wrapping_sub(o.x)),
                K::Bin32 => slots[a] = S::of_i32(bin_i32(o.code, slots[b].i32(), slots[c].i32())?),
                K::Bin32Imm => slots[a] = S::of_i32(bin_i32(o.code, slots[b].i32(), o.x as i32)?),
                K::Bin64 => slots[a] = S::of_i64(bin_i64(o.code, slots[b].i64(), slots[c].i64())?),
                K::Bin64Imm => slots[a] = S::of_i64(bin_i64(o.code, slots[b].i64(), o.x)?),
                K::Cmp32 => slots[a] = S::of_i32(i32::from(cmp_i32(o.code, slots[b].i32(), slots[c].i32()))),
                K::Cmp32Imm => slots[a] = S::of_i32(i32::from(cmp_i32(o.code, slots[b].i32(), o.x as i32))),
                K::Cmp64 => slots[a] = S::of_i32(i32::from(cmp_i64(o.code, slots[b].i64(), slots[c].i64()))),
                K::Cmp64Imm => slots[a] = S::of_i32(i32::from(cmp_i64(o.code, slots[b].i64(), o.x))),
                K::Eqz32 => slots[a] = S::of_i32(i32::from(slots[b].i32() == 0)),
                K::Eqz64 => slots[a] = S::of_i32(i32::from(slots[b].i64() == 0)),
                K::ExtendU => slots[a] = S::of_i64(i64::from(slots[b].i32() as u32)),
                K::ExtendS => slots[a] = S::of_i64(i64::from(slots[b].i32())),
                K::Wrap => slots[a] = S::of_i32(slots[b].i64() as i32),
                K::Select => {
                    slots[a] = if slots[o.x as usize].i32() != 0 { slots[b] } else { slots[c] };
                }
                K::Br => {
                    if o.back {
                        store.tick()?;
                    }
                    pc = c;
                    continue;
                }
                K::BrNz | K::BrZ => {
                    if (slots[b].i32() != 0) == (o.k == K::BrNz) {
                        if o.back {
                            store.tick()?;
                        }
                        pc = c;
                        continue;
                    }
                    if o.exit_tick {
                        store.tick()?;
                    }
                }
                K::BrCmp32 | K::BrCmp32Imm => {
                    let rhs = if o.k == K::BrCmp32 { slots[b].i32() } else { o.x as i32 };
                    if cmp_i32(o.code, slots[a].i32(), rhs) {
                        if o.back {
                            store.tick()?;
                        }
                        pc = c;
                        continue;
                    }
                    if o.exit_tick {
                        store.tick()?;
                    }
                }
                K::BrCmp64 | K::BrCmp64Imm => {
                    let rhs = if o.k == K::BrCmp64 { slots[b].i64() } else { o.x };
                    if cmp_i64(o.code, slots[a].i64(), rhs) {
                        if o.back {
                            store.tick()?;
                        }
                        pc = c;
                        continue;
                    }
                    if o.exit_tick {
                        store.tick()?;
                    }
                }
                K::LoadI32 => {
                    let mem = store.memories.get(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[b].i64() as u64 } else { u64::from(slots[b].i32() as u32) };
                    slots[a] = S::of_i32(i32::from_le_bytes(*window::<4>(&mem.bytes, addr, o.x as u64)?));
                }
                K::LoadI64 => {
                    let mem = store.memories.get(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[b].i64() as u64 } else { u64::from(slots[b].i32() as u32) };
                    slots[a] = S::of_i64(i64::from_le_bytes(*window::<8>(&mem.bytes, addr, o.x as u64)?));
                }
                K::StoreI32 => {
                    let mem = store.memories.get_mut(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[a].i64() as u64 } else { u64::from(slots[a].i32() as u32) };
                    *window_mut::<4>(&mut mem.bytes, addr, o.x as u64)? = slots[b].i32().to_le_bytes();
                }
                K::StoreI64 => {
                    let mem = store.memories.get_mut(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[a].i64() as u64 } else { u64::from(slots[a].i32() as u32) };
                    *window_mut::<8>(&mut mem.bytes, addr, o.x as u64)? = slots[b].i64().to_le_bytes();
                }
                K::AddLoadI32 => {
                    let t = (o.x & 0xffff_ffff) as usize;
                    slots[t] = S::of_i32(slots[b].i32().wrapping_add(slots[c].i32()));
                    // The load's own op, for a trap's offset.
                    pc += 1;
                    let mem = store.memories.get(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[t].i64() as u64 } else { u64::from(slots[t].i32() as u32) };
                    slots[a] = S::of_i32(i32::from_le_bytes(*window::<4>(&mem.bytes, addr, (o.x as u64) >> 32)?));
                }
                K::LoadStoreI32 => {
                    let mem = store.memories.get_mut(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[b].i64() as u64 } else { u64::from(slots[b].i32() as u32) };
                    let v = *window::<4>(&mem.bytes, addr, o.x as u64 & 0xffff_ffff)?;
                    slots[a] = S::of_i32(i32::from_le_bytes(v));
                    // The store's own op, for a trap's offset.
                    pc += 1;
                    let to = if mem.is64 { slots[c].i64() as u64 } else { u64::from(slots[c].i32() as u32) };
                    *window_mut::<4>(&mut mem.bytes, to, (o.x as u64) >> 32)? = v;
                }
                K::AddLoadI64 => {
                    let t = (o.x & 0xffff_ffff) as usize;
                    slots[t] = S::of_i32(slots[b].i32().wrapping_add(slots[c].i32()));
                    // The load's own op, for a trap's offset.
                    pc += 1;
                    let mem = store.memories.get(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[t].i64() as u64 } else { u64::from(slots[t].i32() as u32) };
                    slots[a] = S::of_i64(i64::from_le_bytes(*window::<8>(&mem.bytes, addr, (o.x as u64) >> 32)?));
                }
                K::LoadStoreI64 => {
                    let mem = store.memories.get_mut(mem0).ok_or(Trap::NoMemory)?;
                    let addr = if mem.is64 { slots[b].i64() as u64 } else { u64::from(slots[b].i32() as u32) };
                    let v = *window::<8>(&mem.bytes, addr, o.x as u64 & 0xffff_ffff)?;
                    slots[a] = S::of_i64(i64::from_le_bytes(v));
                    // The store's own op, for a trap's offset.
                    pc += 1;
                    let to = if mem.is64 { slots[c].i64() as u64 } else { u64::from(slots[c].i32() as u32) };
                    *window_mut::<8>(&mut mem.bytes, to, (o.x as u64) >> 32)? = v;
                }
                // The rare and large arms run out of line (`#[cold]`), so the hot arms keep the loop to themselves.
                K::Load => load_any(&o, &mut slots, store, data)?,
                K::Store => store_any(&o, &slots, store, data)?,
                K::GlobalGet => {
                    slots[a] = S::of(*store.globals.get(data.maps.global(o.x as u32)).ok_or(Trap::UndefinedGlobal)?);
                }
                K::GlobalSet => {
                    *store.globals.get_mut(data.maps.global(o.x as u32)).ok_or(Trap::UndefinedGlobal)? = slots[b].val();
                }
                K::BrTable => {
                    let i = slots[a].i32() as u32 as usize;
                    pc = lw.tables[b + i.min(c)] as usize;
                    continue;
                }
                K::Fixed => fixed(&o, &mut slots, &mut scratch, dec, &ctx, store)?,
                K::Exec => exec(&o, &mut slots, &mut scratch, dec, &ctx, store)?,
                K::CallIndirect => {
                    if let Err(e) = call_indirect(&o, &mut slots, dec, &ctx, store, depth) {
                        pc = on_call_error(e, pc, lw, &ctx, store, &mut caught, &mut pending)?;
                        continue;
                    }
                }
                K::Call => {
                    // A frame waiting on a call is charged what it holds (contract v50).
                    let held = slots.capacity() * core::mem::size_of::<S>();
                    store.charge_frame(held)?;
                    let r = S::call_with(&slots[b..b + c], store, |store, args| {
                        super::call_function(code, host_funcs, store, inst, o.x as u32, args, depth + 1)
                    });
                    store.stack_bytes -= held;
                    match r {
                        Ok(results) => {
                            let nr = results.len();
                            S::put(slots.get_mut(b..b + nr).ok_or(Trap::StackUnderflow)?, &results);
                            store.give_values(results);
                        }
                        Err(e) => {
                            pc = on_call_error(e, pc, lw, &ctx, store, &mut caught, &mut pending)?;
                            continue;
                        }
                    }
                }
                K::Return => return Ok(S::results(&mut slots, b, c, store)),
                K::Unreachable => return Err(Trap::Unreachable),
                K::BrNull | K::BrNonNull => {
                    if (slots[b] == S::NULL) == (o.k == K::BrNull) {
                        pc = c;
                        continue;
                    }
                }
                K::BrCast | K::BrCastDesc => {
                    if cast_jumps(&o, &slots, dec, &ctx, store)? {
                        pc = c;
                        continue;
                    }
                }
                K::CallRef => {
                    if let Err(e) = call_ref(&o, &mut slots, &ctx, store, depth) {
                        pc = on_call_error(e, pc, lw, &ctx, store, &mut caught, &mut pending)?;
                        continue;
                    }
                }
                K::TailCall | K::TailCallIndirect | K::TailCallRef => {
                    *tail_out = Some(tail_call(&o, &slots, dec, &ctx, store)?);
                    return Ok(Vec::new());
                }
                K::Throw | K::ThrowRef | K::Rethrow => {
                    let exn = thrown(&o, &slots, &ctx, store, &caught)?;
                    pc = unwind(lw, &ctx, store, pc, exn, &mut caught, &mut pending)?;
                    continue;
                }
                K::CatchVals => catch_vals(&o, &mut slots, store, &mut pending)?,
            }
            pc += 1;
        }
    })();
    *pc_out = pc;
    // Empty when a `Return` handed the frame's vector over as the results.
    if slots.capacity() != 0 {
        S::give(store, slots);
    }
    r
}

/// The `N` bytes at `addr + off`, or the bounds trap (W20: one checked sum and one range check, where
/// `mem_at` and then the slice checked twice). Out of bounds exactly when `mem_at` says so: the sum overflows, or
/// the access runs past the end.
#[inline(always)]
fn window<const N: usize>(bytes: &[u8], addr: u64, off: u64) -> Result<&[u8; N]> {
    addr.checked_add(off)
        .and_then(|ea| usize::try_from(ea).ok())
        .and_then(|i| bytes.get(i..))
        .and_then(<[u8]>::first_chunk::<N>)
        .ok_or(Trap::MemoryOutOfBounds)
}

/// [`window`], to write.
#[inline(always)]
fn window_mut<const N: usize>(bytes: &mut [u8], addr: u64, off: u64) -> Result<&mut [u8; N]> {
    addr.checked_add(off)
        .and_then(|ea| usize::try_from(ea).ok())
        .and_then(|i| bytes.get_mut(i..))
        .and_then(<[u8]>::first_chunk_mut::<N>)
        .ok_or(Trap::MemoryOutOfBounds)
}

/// `K::Load`: any load, on any memory, by its opcode.
#[cold]
#[inline(never)]
fn load_any<S: Slot>(o: &SOp, slots: &mut [S], store: &Pools, data: &super::InstanceData) -> Result<()> {
    let mem = store.memories.get(data.maps.mem(o.c)).ok_or(Trap::NoMemory)?;
    let b = o.b as usize;
    let addr = if mem.is64 { slots[b].i64() as u64 } else { u64::from(slots[b].i32() as u32) };
    let w = access_width(o.code);
    let at = mem_at(addr, o.x as u64, w, mem.bytes.len())?;
    let mut raw = [0u8; 8];
    raw[..w].copy_from_slice(&mem.bytes[at..at + w]);
    slots[o.a as usize] = S::of(loaded(o.code, u64::from_le_bytes(raw)));
    Ok(())
}

/// `K::Store`: any store, on any memory, by its opcode.
#[cold]
#[inline(never)]
fn store_any<S: Slot>(o: &SOp, slots: &[S], store: &mut Pools, data: &super::InstanceData) -> Result<()> {
    let mem = store.memories.get_mut(data.maps.mem(o.c)).ok_or(Trap::NoMemory)?;
    let a = o.a as usize;
    let addr = if mem.is64 { slots[a].i64() as u64 } else { u64::from(slots[a].i32() as u32) };
    let w = access_width(o.code);
    let at = mem_at(addr, o.x as u64, w, mem.bytes.len())?;
    // Every value's bits sit in the slot's low end (an i32 zero-extended, a float as its bits), so the low `w`
    // bytes are what each store writes.
    mem.bytes[at..at + w].copy_from_slice(&slots[o.b as usize].bits().to_le_bytes()[..w]);
    Ok(())
}

/// The generic ops' operand stack, empty, with room for `need` values: made at its first use (most bodies never
/// need one) and grown only here, fallibly (C71, H5); `exec_fixed` then pushes no more than an op's results.
fn scratch_frame(scratch: &mut Option<Frame>, need: usize) -> Result<&mut Frame> {
    let f = scratch.get_or_insert_with(|| Frame { vstack: Vec::new() });
    f.vstack.clear();
    if f.vstack.capacity() < need {
        f.vstack.try_reserve_exact(need).map_err(|_| Trap::CallStackExhausted)?;
    }
    Ok(f)
}

/// `K::Fixed`: the stack IR's instruction at `o.pc` on the scratch operand stack, its operands read from their
/// slots, its result (if any) written to `a`.
#[cold]
#[inline(never)]
fn fixed<S: Slot>(o: &SOp, slots: &mut [S], scratch: &mut Option<Frame>, dec: &Decoded, ctx: &Ctx, store: &mut Pools) -> Result<()> {
    let instr = dec.ir.get(o.pc as usize).ok_or(Trap::UnsupportedInstruction)?;
    let n = o.code & 0xf;
    let (a, b, c) = (o.a as usize, o.b as usize, o.c as usize);
    // The GC field accesses straight to `gc_load` / `gc_store`, their operands where they are: through the
    // scratch stack a loop of `struct.get` / `struct.set` ran 5% slower than the stack machine's own arms
    // (measured for 5.2.0). Each shape is checked against the lowering's counts; any other goes the general way.
    match (instr.op, &instr.imm, n, o.code >> 4) {
        (Op::StructGet | Op::StructGetS | Op::StructGetU, &Imm::GcField { type_index, field }, 1, 1) => {
            let signed = instr.op == Op::StructGetS;
            slots[a] = S::of(super::gc_load(ctx.code, ctx.inst, store, slots[b].val(), type_index, field, 0, signed)?);
            return Ok(());
        }
        (Op::StructSet, &Imm::GcField { type_index, field }, 2, 0) => {
            return super::gc_store(ctx.code, ctx.inst, store, slots[b].val(), type_index, field, 0, slots[c].val());
        }
        (Op::ArrayGet | Op::ArrayGetS | Op::ArrayGetU, &Imm::GcType(ti), 2, 1) => {
            let index = slots[c].i32() as u32 as usize;
            slots[a] = S::of(super::gc_load(ctx.code, ctx.inst, store, slots[b].val(), ti, 0, index, instr.op == Op::ArrayGetS)?);
            return Ok(());
        }
        (Op::ArraySet, &Imm::GcType(ti), 3, 0) => {
            let index = slots[c].i32() as u32 as usize;
            return super::gc_store(ctx.code, ctx.inst, store, slots[b].val(), ti, 0, index, slots[o.x as usize].val());
        }
        _ => {}
    }
    let f = scratch_frame(scratch, 4)?;
    if n > 0 {
        f.vstack.push(slots[o.b as usize].val());
    }
    if n > 1 {
        f.vstack.push(slots[o.c as usize].val());
    }
    if n > 2 {
        f.vstack.push(slots[o.x as usize].val());
    }
    super::exec_fixed(f, ctx, store, instr)?;
    let pushes = usize::from(o.code >> 4);
    // The lowering's count and the instruction's own must agree; a difference is a defect, refused, not run on.
    if f.vstack.len() != pushes {
        return Err(Trap::StackUnderflow);
    }
    if pushes == 1 {
        slots[o.a as usize] = S::of(f.vstack[0]);
    }
    Ok(())
}

/// `K::Exec`: the same for any count, the `c` operands from slots `b..` and the `x` results back to `b..`.
#[cold]
#[inline(never)]
fn exec<S: Slot>(o: &SOp, slots: &mut [S], scratch: &mut Option<Frame>, dec: &Decoded, ctx: &Ctx, store: &mut Pools) -> Result<()> {
    let (b, n, m) = (o.b as usize, o.c as usize, o.x as usize);
    let f = scratch_frame(scratch, n.max(m))?;
    f.vstack.extend(slots[b..b + n].iter().map(|s| s.val()));
    let instr = dec.ir.get(o.pc as usize).ok_or(Trap::UnsupportedInstruction)?;
    super::exec_fixed(f, ctx, store, instr)?;
    if f.vstack.len() != m {
        return Err(Trap::StackUnderflow);
    }
    S::put(&mut slots[b..b + m], &f.vstack);
    Ok(())
}

/// Call function `f` of instance `owner` with the `c` arguments in slots `b..`; its results land in slots `b..`.
fn call_into<S: Slot>(o: &SOp, slots: &mut Vec<S>, ctx: &Ctx, store: &mut Pools, depth: usize, owner: usize, f: u32) -> Result<()> {
    let (b, c) = (o.b as usize, o.c as usize);
    // A frame waiting on a call is charged what it holds (contract v50).
    let held = slots.capacity() * core::mem::size_of::<S>();
    store.charge_frame(held)?;
    let r = S::call_with(&slots[b..b + c], store, |store, args| {
        super::call_function(ctx.code, ctx.host_funcs, store, owner, f, args, depth + 1)
    });
    store.stack_bytes -= held;
    let results = r?;
    let nr = results.len();
    S::put(slots.get_mut(b..b + nr).ok_or(Trap::StackUnderflow)?, &results);
    store.give_values(results);
    Ok(())
}

/// `K::CallIndirect`: the callee through the table, checked ([`super::indirect_target`]), then called.
#[cold]
#[inline(never)]
fn call_indirect<S: Slot>(o: &SOp, slots: &mut Vec<S>, dec: &Decoded, ctx: &Ctx, store: &mut Pools, depth: usize) -> Result<()> {
    let Some(Imm::CallIndirect(ci)) = dec.ir.get(o.pc as usize).map(|i| &i.imm) else {
        return Err(Trap::UnsupportedInstruction);
    };
    let (owner, f, _) = super::indirect_target(ctx, store, ci, slots[o.a as usize].val())?;
    call_into(o, slots, ctx, store, depth, owner, f)
}

/// The function a funcref names: its own instance's (a reference that came through a shared table belongs to
/// another), or the null-reference trap.
fn funcref_target(r: Value) -> Result<(usize, u32)> {
    if r == NULL_REF {
        return Err(Trap::NullReference);
    }
    Ok((super::funcref_instance(r), super::funcref_index(r)))
}

/// `K::CallRef`: `call_ref` through the funcref in slot `a`.
#[cold]
#[inline(never)]
fn call_ref<S: Slot>(o: &SOp, slots: &mut Vec<S>, ctx: &Ctx, store: &mut Pools, depth: usize) -> Result<()> {
    let (owner, f) = funcref_target(slots[o.a as usize].val())?;
    call_into(o, slots, ctx, store, depth, owner, f)
}

/// The tail calls: the callee and its arguments, which [`super::call_function`] runs in this frame's place.
#[cold]
#[inline(never)]
fn tail_call<S: Slot>(o: &SOp, slots: &[S], dec: &Decoded, ctx: &Ctx, store: &Pools) -> Result<TailCall> {
    let (inst, func) = match o.k {
        K::TailCall => (ctx.inst, o.x as u32),
        K::TailCallIndirect => {
            let Some(Imm::CallIndirect(ci)) = dec.ir.get(o.pc as usize).map(|i| &i.imm) else {
                return Err(Trap::UnsupportedInstruction);
            };
            let (owner, f, _) = super::indirect_target(ctx, store, ci, slots[o.a as usize].val())?;
            (owner, f)
        }
        _ => funcref_target(slots[o.a as usize].val())?,
    };
    let (b, c) = (o.b as usize, o.c as usize);
    Ok(TailCall { inst, func, args: slots[b..b + c].iter().map(|s| s.val()).collect() })
}

/// `K::BrCast` / `K::BrCastDesc`: whether the jump is taken, by the cast target of the `br_on_cast*` at `o.pc`.
#[cold]
#[inline(never)]
fn cast_jumps<S: Slot>(o: &SOp, slots: &[S], dec: &Decoded, ctx: &Ctx, store: &Pools) -> Result<bool> {
    let Some(Imm::BrCast(bc)) = dec.ir.get(o.pc as usize).map(|i| &i.imm) else {
        return Err(Trap::UnsupportedInstruction);
    };
    let v = slots[o.a as usize].val();
    let matched = if o.k == K::BrCastDesc {
        let desc = slots[o.b as usize].val();
        if desc == NULL_REF {
            return Err(Trap::NullDescriptor);
        }
        super::desc_eq_matches(ctx.code, store, v, desc, bc.dst)
    } else {
        super::ref_matches(ctx.module, ctx.code, store, ctx.inst, v, bc.dst)
    };
    Ok(matched == (o.code == 0))
}

/// The exception `throw`, `throw_ref` or `rethrow` raises.
#[cold]
#[inline(never)]
fn thrown<S: Slot>(o: &SOp, slots: &[S], ctx: &Ctx, store: &Pools, caught: &[Option<Exception>]) -> Result<Exception> {
    match o.k {
        K::Throw => {
            let (b, c) = (o.b as usize, o.c as usize);
            Ok(Exception { tag: ctx.maps.tag(o.x as u32), values: slots[b..b + c].iter().map(|s| s.val()).collect() })
        }
        K::ThrowRef => {
            let r = slots[o.a as usize].val();
            if r == NULL_REF {
                return Err(Trap::NullReference);
            }
            let ei = usize::try_from(r).map_err(|_| Trap::NullReference)?;
            // An out-of-range exnref is only reachable from an unvalidated module.
            Ok(store.exn_store.get(ei).ok_or(Trap::NullReference)?.clone())
        }
        _ => caught.get(o.x as usize).and_then(Clone::clone).ok_or(Trap::UncaughtException),
    }
}

/// Raise `exn` from op `at`: the landing pad of the first handler outward that catches it, with the exception
/// left in `pending` for the pad (and, for a legacy `try`, kept in its catch slot for `rethrow`); or, when no
/// handler here catches it, the exception parked on the store and [`Trap::UncaughtException`], which unwinds
/// to the caller. The search is the one the stack machine made (its `Frame::throw_exception`, until 5.2.0):
/// `try_table` clauses and legacy `catch`es by tag (the catching instance's tag map), `catch_all`, and `delegate` handing on past the handlers
/// between it and its label.
#[cold]
#[inline(never)]
fn unwind(
    lw: &Lowered,
    ctx: &Ctx,
    store: &mut Pools,
    at: usize,
    exn: Exception,
    caught: &mut Vec<Option<Exception>>,
    pending: &mut Option<Exception>,
) -> Result<usize> {
    let mut e = lw.sites.binary_search_by_key(&(at as u32), |s| s.0).map_or(NO_HANDLER, |k| lw.sites[k].1);
    while let Some(h) = lw.handlers.get(e as usize) {
        match &h.kind {
            HKind::Table(clauses) => {
                for &(kind, tag, pad) in clauses {
                    let matches = match kind {
                        CatchKind::Catch | CatchKind::CatchRef => ctx.maps.tag(tag) == exn.tag,
                        CatchKind::CatchAll | CatchKind::CatchAllRef => true,
                    };
                    if matches {
                        *pending = Some(exn);
                        return Ok(pad as usize);
                    }
                }
                e = h.parent;
            }
            HKind::Legacy { clauses, caught: slot } => {
                for &(tag, pad) in clauses {
                    if tag.is_none_or(|t| ctx.maps.tag(t) == exn.tag) {
                        if caught.len() < lw.n_caught as usize {
                            caught.resize(lw.n_caught as usize, None);
                        }
                        caught[*slot as usize] = Some(exn.clone());
                        *pending = Some(exn);
                        return Ok(pad as usize);
                    }
                }
                e = h.parent;
            }
            HKind::Delegate(next) => e = *next,
        }
    }
    store.pending_exn = Some(exn);
    Err(Trap::UncaughtException)
}

/// An error out of a call at op `at`: an exception a handler here catches resumes at its landing pad (and the
/// frames the unwind recorded are dropped: the failure did not happen); anything else keeps unwinding.
#[cold]
#[inline(never)]
fn on_call_error(
    e: Trap,
    at: usize,
    lw: &Lowered,
    ctx: &Ctx,
    store: &mut Pools,
    caught: &mut Vec<Option<Exception>>,
    pending: &mut Option<Exception>,
) -> Result<usize> {
    if e != Trap::UncaughtException || lw.sites.is_empty() {
        return Err(e);
    }
    // Nothing here can catch an exception it never received.
    let Some(exn) = store.pending_exn.take() else {
        return Err(e);
    };
    let pad = unwind(lw, ctx, store, at, exn, caught, pending)?;
    store.backtrace.clear();
    Ok(pad)
}

/// `K::CatchVals`: a landing pad takes the pending exception: its values into slots `a..`, then its exnref.
#[cold]
#[inline(never)]
fn catch_vals<S: Slot>(o: &SOp, slots: &mut [S], store: &mut Pools, pending: &mut Option<Exception>) -> Result<()> {
    let exn = pending.take().ok_or(Trap::UncaughtException)?;
    let (a, c) = (o.a as usize, o.c as usize);
    // A `catch_all` takes none of the values (`b` 0); a `catch` takes all of them, its tag's count.
    if o.b == 1 {
        if exn.values.len() != c {
            return Err(Trap::StackUnderflow);
        }
        S::put(&mut slots[a..a + c], &exn.values);
    }
    if o.x == 1 {
        let ei = store.exn_store.len();
        if ei >= store.limits.max_exn_boxes {
            return Err(Trap::ExnStoreExhausted);
        }
        store.exn_store.push(exn);
        slots[a + c] = S::of(ei as Value);
    }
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

    /// Every instruction [`narrow_fits`] admits by its opcode range takes and makes only numbers (an address is an
    /// `i32` or an `i64`), by the shared definitions (D1): none can put a reference or a `v128` in a narrow slot.
    #[test]
    fn the_narrow_ranges_hold_only_numbers() {
        let mut seen = 0;
        for d in crate::definitions::OPCODES {
            let Some(o) = Op::from_text_name(d.name) else { continue };
            let w = o as u16;
            let bulk = matches!(o, Op::MemoryInit | Op::DataDrop | Op::MemoryCopy | Op::MemoryFill);
            if !((0x28..=0xc4).contains(&w) || (0x129..=0x134).contains(&w) || bulk) {
                continue;
            }
            let (ins, outs) = d.signature.unwrap_or_else(|| panic!("{} has no signature", d.name));
            for t in ins.iter().chain(outs) {
                assert!(matches!(*t, "i32" | "i64" | "f32" | "f64" | "addr" | "len"), "{}: {t}", d.name);
            }
            seen += 1;
        }
        // 0x28-0xc4 (157), the wide arithmetic and saturating truncations (12), the four bulk memory ops.
        assert_eq!(seen, 173);
    }

    /// Which bodies run narrow: numbers only, every type they name (a block's, a callee's, a global's) numbers too.
    #[test]
    fn a_body_naming_a_reference_or_a_vector_stays_wide() {
        let src = r#"(module
          (type $n (func (param i32) (result i32)))
          (type $r (func (param externref) (result i32)))
          (table 1 funcref)
          (global $gi (mut i32) (i32.const 0))
          (global $gr (mut externref) (ref.null extern))
          (func $num (type $n) (i32.add (local.get 0) (global.get $gi)))
          (func $ref (type $r) (ref.is_null (local.get 0)))
          (func $calls_num (result i32) (call $num (i32.const 1)))
          (func $calls_ref (result i32) (call $ref (ref.null extern)))
          (func $reads_gr (result i32) (ref.is_null (global.get $gr)))
          (func $ind_num (result i32) (call_indirect (type $n) (i32.const 1) (i32.const 0)))
          (func $ind_ref (result i32) (call_indirect (type $r) (ref.null extern) (i32.const 0)))
          (func $block_num (result i32) (block (type $n) (i32.const 1)))
          (func $block_v128 (result i32) (block (result v128) (v128.const i64x2 0 0)) (drop) (i32.const 0))
          (func $local_ref (local externref) (i32.const 0) (drop))
          (func $mem (param i32) (result i64) (memory.fill (i32.const 0) (i32.const 0) (i32.const 0))
            (i64.load (local.get 0)))
          (memory 1))"#;
        let bytes = crate::wat::assemble(src.as_bytes()).expect("assemble");
        let module = crate::module::decode(&bytes).expect("decode");
        let narrow: Vec<bool> = (0..module.code.len())
            .map(|i| {
                let ty = module.func_sig_ref(module.functions[i]).expect("type");
                let code = &module.code[i];
                let mut types = ty.params.clone();
                for l in &code.locals {
                    types.extend(core::iter::repeat_n(l.ty, l.count as usize));
                }
                narrow_fits(&code.decode_ir().expect("ir"), &module, &types, &ty.results)
            })
            .collect();
        assert_eq!(narrow, [true, false, true, false, false, true, false, true, false, false, true]);
    }
}
