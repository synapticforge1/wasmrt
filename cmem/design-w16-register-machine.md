# W16 item 6 — a register machine: the scope

Status (2026-12-18): phase 0 BUILT and past its gate (12-17: `sum` 2.87x, load/store 2.29x vs 5.1.2, `a82560f`);
phase 1 BUILT, `0a21858`; phases 2 and 3 BUILT 12-18, uncommitted: the register machine runs every function and the
stack loop is gone (§8, §9). §1-§8 describe the two-path state they were written in. Decided 2026-12-17 (§7). Follows
[design-w16-interpreter-speed.md](design-w16-interpreter-speed.md) §4 item 6 and §5 (items 1-5 built: `sum` −26%,
load/store −35%, sort + map −31%, `fib` level against 5.0.3). Facts below are from the tree at `dbc6e21`.

## 1. What it is, and why it is next

Today every Wasm op is one trip through `run`'s `match instr.op` and moves values through a per-frame `Vec<u128>`
operand stack. After items 1-5, dispatch is still one indirect jump per op and the stack traffic remains (~1.9 ns an
op before W16; `sum` is 14 ops an iteration). A **register machine** lowers each function once into a second,
private instruction form whose operands are **slots** in one per-frame array (the locals first, then the
temporaries the stack would have held). `local.get`s mostly disappear (an op reads the local's slot directly), so
the same loop runs fewer, wider instructions, with no push, pop or label stack.

`sum`'s loop body, as an illustration (not measured): 14 stack ops become about 4 slot ops: add, add-immediate,
compare-immediate, branch-if. wasmi (Apache-2.0 OR MIT, `reference-projects.md`) made the same move for the same
reason. The 2-3x in item 6 is an estimate from that kind of engine, **not a measurement**; §5 says how to measure
it before committing.

## 2. What is there today (the seams)

| part | today | what a register machine changes |
| --- | --- | --- |
| IR | `Instr {op, offset, imm}` (32 B); `Decoded {ir, end_of, else_of, try_info, fused}`, lazy (`interp.rs` 1016) | a lowered body beside it, built then |
| `Op` | 258 variants from the shared definitions; H10: each is a D1 instruction (`definitions.ts` 274-301) | NOT extended: slot ops are a **private** type |
| dispatch | two `match`es in `run` (3314-5794), the second ending in `exec_numeric` / `exec_simd` / `exec_atomic` | one `match` over the slot ops |
| values | `Value = u128` (public: the C ABI and `wasmrt-web` use it and its reference tags) | unchanged: a slot is a `u128` |
| frame | `Frame {locals: Vec, vstack: Vec, labels: Vec}`, pooled; native recursion per Wasm call, cap 512 | one slot array per frame (locals + temporaries, its size known at lowering) |
| branches | resolved at run time through the label stack (`Frame::branch`, 2923) | target pc and the slot copies precomputed; no label stack |
| helpers | `exec_numeric`, `exec_simd`, `exec_atomic`, `exec_memory` pop and push the frame | functions of their operands (arithmetic reused) |
| exceptions | `throw_exception` walks the label stack (2976-3102); legacy `try` / `delegate` via `try_info` | a handler table per body (pc range → slot height, target), walked on a throw |

Size of what moves: `interp.rs` is 10,873 lines, of which the run loop and the exec helpers are about 4,500 (3314-
7440). `validate.rs` (5,426) and the decoder are untouched: validation stays the gate, lowering runs after it.

## 3. What must not change (the contract and the tests pin it)

- **Results**: the spec suite 64,603 / 0 / 0 over 288 files; S1 / S2 / S3; the contract's CLI rows (`interop*.md`).
- **Trap offsets and backtraces**: each slot op keeps the index of the Wasm instruction it came from, so a trap
  reports that instruction's offset (`offsets_point_at_the_trapping_instruction`, `a_trap_in_a_hot_op_reports_its_own_offset`,
  `a_fused_br_if_traps_at_its_own_offset`, `cli_reports_offsets.rs`).
- **The iteration unit**: one tick per back edge and per tail-call hop (`iteration_budget.rs`, all 6 tests).
- **Call depth**: 512 by default, the frozen oracle's (`the_default_call_depth_still_matches_the_frozen_oracle`).
- **Frame memory** (contract v50): a frame's held bytes are charged against `max_memory_bytes`
  (`the_frames_waiting_on_calls_are_bounded_by_the_memory_budget`); the slot array becomes the charge.
- **Exceptions**: the `eh_*` tests, legacy `try` / `delegate`, exnref.
- **Public API**: `Instr`, `Op`, `Value` and its tags stay; the C ABI and `wasmrt-web` use only the public API.
- **Safety**: `forbid(unsafe_code)` (owner: "no unsafe rust is allowed"). Slot access is bounds-checked; lowering
  proves the slot count, so most checks can be one per op, not per operand.

## 4. The shape proposed

1. **Lowering** (`lower.rs`, new): after validation, at the first call, walk the stack IR with the operand height
   known at each point; give stack position `h` the slot `locals + h`; emit slot ops. `local.get` emits nothing
   while it can stay a reference to the local's slot; it is copied out only when a later `local.set` / `local.tee`
   of that local would change a value still waiting on the stack (the known hazard of this translation).
2. **Control flow**: `block` / `loop` / `end` emit nothing; a branch carries its target pc and the copies its arity
   needs (block results moved to the target's slots). `br_table` gets a jump table. Loop branches carry the tick.
3. **Calls**: arguments sit in consecutive slots, so a call copies one range into the callee's array. Native
   recursion and the depth cap stay; tail calls keep today's loop in `call_function`.
4. **Exceptions**: a per-body handler table from lowering; unwinding sets the slot height and jumps.
5. **Superinstructions**: item 5's fusion is replaced, not kept; immediates fold into ops (`add-imm`, `cmp-imm-br`).
6. **Memory**: each lowered body is kept beside `ir` (offsets need it) — measured in the spike; if it is large, the
   offsets move to a side table and `ir` is dropped after lowering.

## 5. How it would be done: a spike first, then phases, each its own review

| phase | what | done when |
| --- | --- | --- |
| **0. spike** (go / no-go) | i32 / i64 arithmetic, locals, `block`, `loop`, `br`, `br_if`, `call`; the rest on `run` | `sum`, `fib`, load/store timed vs 5.1.1; size |
| 1. the core | every MVP op, multi-value, `br_table`, memory, tables, `call_indirect`, the fallback still there | the spec suite's MVP files pass on the new path |
| 2. the rest | SIMD, atomics, GC, references, exceptions, tail calls | all 288 spec files on the new path; fallback unused |
| 3. one interpreter | the stack `run` removed; `fused` removed | the full suite on both platforms; the release |

The fallback (functions the lowering does not yet cover run on today's `run`) keeps every phase shippable and the
spec suite green throughout. The spike is small enough to throw away if the numbers do not justify the rest.

## 6. Costs and risks

- **Effort**: the largest change since the GC work: about 4,500 lines of the run loop and helpers rewritten or
  refactored, plus the lowering (new). Phase 0 is a small fraction of that.
- **Size**: a second IR and its lowering add code; the "small" axis is a goal (`vision.md`). Unknown until the
  spike; item 1 cost +16% for −11% on `sum`.
- **Memory**: one lowered body per called function, beside `ir`; measured in the spike.
- **Correctness**: the risk is in lowering (the `local.set` hazard, block parameters, exceptions). The spec suite,
  the contract rows and a differential run against wasmtime on generated modules (as item 5's fusion had: 360
  runs, 0 differences) guard it; each phase gets the five-class review.
- **wazmrt**: not affected. The contract describes behaviour, not the interpreter.
- **W19 (`wasmrt-web`)**: gains the same speed; its size grows with the CLI's.

## 7. Decisions for the owner

🔒 **Decided 2026-12-17** (owner: "1: yes, 2: I agree, 3: I agree, 4: after"): (1) the spike is built; (2) the slot
ops are a private type, outside H10's D1 rule, which binds `Op` only; (3) go on past the spike if `sum` and the
load/store loop are at least 1.5x faster, the size growth reported, not capped; (4) the spike comes AFTER W18.
The questions as asked:

1. **Run the spike (phase 0)?** It is the measurement the 2-3x estimate needs; nothing ships from it by itself.
2. **The slot ops as a private type outside the D1 rule.** H10 binds `Op` (public, generated from the shared
   definitions); a private lowered form is an implementation detail, like `fused` today. Confirm this reading.
3. **What gain justifies the rest**, and **what size growth is acceptable** (for comparison: item 1 traded +16% CLI
   size for −11% on `sum`). Suggested: go on if `sum` and the load/store loop are at least 1.5x faster, with size
   growth reported, not capped.
4. **Order against W18** (WASI preview 0 / 1, open-work.md): the spike first, or W18 first.

## 8. What phases 0 and 1 built (2026-12-17 / 12-18)

- **Shape as §4**, in `src/regs.rs` (a child module of `interp`): lowered at the first call into `Decoded::lowered`;
  a body it does not cover answers `None` and runs on `run`; `WASMRT_NO_REGS` (std only) turns it off.
- **Phase 1 additions:** floats; multi-value; an `if` with parameters copies them to save slots (numbered above
  the operand stack when its peak is known) and back at the `else`; loads / stores of every width on any memory
  (full-width i32 / i64 on memory 0 apart, hot); globals; `br_table` through per-target stubs; `call_indirect`.
- **One generic op, `K::Fixed`,** instead of a second copy of the numeric, bulk-memory, table and segment
  instructions: the operands go on a scratch frame and `exec_fixed` runs the stack loop's own code. Admitted by
  `fixed_effect` (opcode ranges), held to the shared definitions by a unit test. Shared with `run`:
  `indirect_target` and `exec_tables_and_segments`, moved out of its big match unchanged.
- **Placement matters:** splitting out the load / store kinds cost `sum` 375 to 438 ms though its loop has none;
  moving the rare arms to `#[cold]` helpers brought it to 406. Measure every arm added to `run`'s match.
- **Checking:** `scripts/regs-diff.ts` runs `wasm-tools smith` modules with the machine on and off and requires
  identical output (straight-line modules for values, full ones for control flow and traps). A planted defect in
  the generic op was caught in 7 modules; one in `add`-with-immediate was not (random code rarely makes it): the
  spec suite and the workloads cover what the generator does not.

## 9. What phases 2 and 3 built (2026-12-18)

- **Phase 2, the rest of the language:** new op kinds for `br_on_null` / `non_null` / `cast` / `cast_desc`,
  `call_ref`, the three tail calls, `throw` / `throw_ref` / `rethrow`, and `CatchVals` (a landing pad). Exceptions:
  each `try_table` and legacy `try` is a `Handler` (its clauses, or its `catch`es, or a `delegate`'s target) with
  its parent; every op that can raise inside one is a `site` (op index → innermost handler, sorted); `unwind`
  mirrors the stack loop's `throw_exception` and parks an uncaught exception on the store as before. Landing pads
  sit out of line behind a jump. Every other instruction is data and goes through `K::Fixed` (≤ 3 operands, ≤ 1
  result, in place) or `K::Exec` (a contiguous run) on `exec_fixed`, admitted by `effect(instr, module)`.
- **Guards for unvalidated bodies** (instantiation does not validate): locals, labels, stack depth and the
  function's own `end` are checked while lowering, and a final "fits" check bounds every slot, jump target, table
  entry, pad and rethrow slot. A body that fails it is `None`.
- **Phase 3:** lowering is mandatory (`Decoded::lowered: Box<Lowered>`; `None` traps `UnsupportedInstruction`
  at the first call); `run`, fusion (`fused`), `Label`, `precompute_control_flow`, `LegacyTry`, the spare label
  vectors, `reserve_frame` and `WASMRT_NO_REGS` deleted; `Frame` is now only the generic op's operand stack.
- **Measured:** the generic op made a struct get/set loop 5% slower than the stack loop's own arms; `fixed` now
  calls `gc_load` / `gc_store` directly for those shapes (21% faster than 5.1.2). A SIMD loop is level with 5.1.2.
- **Checking now:** there is one path, so `exec-diff.ts` compares this build with ANOTHER CLI (5.1.2's stack
  machine: 0 differences, 2,323 calls); the spec suite on the one path; testing.md.
