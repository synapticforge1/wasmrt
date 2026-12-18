# W20 — wasmrt against wasmtime over the test files: measured, what changed, what is left

Owner, 2026-12-17: "we need a run to check speed of execution between wasmtime and wasmrt for the test files. if we
are seeing great differences … seek out the code sections that are slowing the execution down and optimize them as
much as possible for speed, and memory efficiency". Run 2026-12-18 on win-x64 (i9-13980HX), wasmtime 51.0.2
(`-C cache=n`, the real executable, not scoop's shim), wasmrt at `897f8e4` ("before") and the W20 tree.

## 1. The run (`scripts/speed.ts`, CPU time, best of 9, interleaved)

| workload | wasmrt before | wasmtime | peak memory wasmrt / wasmtime |
| --- | ---: | ---: | ---: |
| `sum(5e7)` | 313 ms | 16 | 4.6 / 15.3 MiB |
| `ldst(5e7)` | 688 | 31 | 5.2 / 15.6 |
| `fib(30)` | 78 | 16 | 5.2 / 15.4 |
| rust `fib(27)` | 16 | 31 | 5.9 / 35.2 |
| rust `work` | 172 | 109 | 10.8 / 38.6 |

⚠️ Windows gives CPU time in ~15.6 ms ticks, so wasmtime's compiled loops read as one or two ticks. The same
workloads on larger inputs, wall time, best of 9, each engine's start-up floor (`f() = 42`) beside them:

| workload | wasmrt (W20) | wasmtime | compute gap, floor subtracted |
| --- | ---: | ---: | ---: |
| floor | 11 ms | 23 | |
| `sum(2e8)` | 1,276 | 66 | ~29x |
| `ldst(1e8)` | 1,434 | 57 | ~42x |
| `fib(32)` | 183 | 33 | ~17x |
| rust `fib(27)` | 22 | 36 | wasmrt ahead end to end |
| rust `work` | 174 | 47 | ~7x (wasmtime's includes compiling 101 KB) |

Reading: memory and start-up are wasmrt's (3-7x less memory, half the floor); sustained compute is the gap an
interpreter has against compiled code. Per op the register machine is ~1.25 ns in `sum`, ~2.4 ns in `work`; a call
~19 ns of overhead beyond its ops (`fib(32)`: 7.05M calls).

## 2. What `work` runs (an op histogram, a temporary build, 71.3M ops)

64-bit loads and stores 19% (`LoadI64` 10.3, `StoreI64` 8.8; the pair `LoadI64 → StoreI64` 7.7%), `i32.add` 19.5%
(with and without an immediate), the generic `Bin64` / `Bin64Imm` ~20% (`rotl`, `xor`, `shl`: SipHash and the
sort), `Cmp64` (`lt_u`) 4.9%, `Copy` / `Const` 4.7%, calls 0.6%.

## 3. Built (2026-12-18, `8c942d5`)

1. **Loop rotation** (`regs::rotate_loops`): a `br` back to a loop whose first op is its exit test becomes that test
   inverted, one dispatch fewer per iteration. In place (no index moves); the iteration is spent on both outcomes
   (`SOp::exit_tick`), so the budget is exact: test `the_count_is_exact_at_the_boundary` (99 traps, 100 finishes;
   it fails when the fall-through tick is removed, checked).
2. **Memory 0's store slot looked up once per frame**, not per load / store.
3. **One range check per fast load / store** (`window`, `window_mut`), where `mem_at` and the slice checked twice.
4. **`Return` hands the frame's own vector back as the results** (no second pooled vector, no copy into it).
5. **`memory.copy` and `table.copy` between two different memories / tables copy straight across** (`apart`):
   before, through a temporary copy of the whole range, allocated infallibly (up to the memory's size: twice the
   memory traffic, and an abort where the host could not give it; the W16 note's `TableCopy` item, with its memory
   twin).
6. `speed.ts`: the shim resolved (`--wasmtime-path` too); no ratio from a reading under one clock tick.

Effect, wall time, best of 15 against "before" on the larger inputs: `sum` −20%, `ldst` −5%, `fib(32)` −5%, rust
`fib` −9%, `work` −2%; `speed.ts` (CPU, best of 9): `sum` 297 vs 391, `ldst` 703 vs 750, `work` 156 vs 172. CLI
1,319,424 B (−1,536). Checked: 723 tests, spec 64,603 / 0 / 0, clippy both OSes, no_std and wasip1 builds, rustdoc,
surface, C gate, v5.1.2's tests, `web-check.ts`; `exec-diff.ts` against "before": 600 modules, 2,831 calls, 0
differences (200 of them `--all-features`).

## 4. Tried and dropped

- **A kind of its own for each common non-trapping op** (32 kinds: `mul`, `and`, `or`, `xor`, `shl`, `shr_s`,
  `shr_u`, `rotl`, both widths, register and immediate): `work` unchanged (251 / 252 ms), `fib(32)` 14-18% SLOWER in
  two runs. The second dispatch on `code` predicts well; more arms in `run` cost the call path (placement, as W16
  phase 1 found).
- No sampling profiler on this machine (only `wpr`, no analyser; perf not in WSL): every change was an A/B build.

## 5. What is left: the gap is structural (the options as listed 12-18; results in §6)

| option | what it buys | cost |
| --- | --- | --- |
| A. calls without native recursion (a frame stack inside `run`) | the ~19 ns per call; `fib`, real programs | large: `run`, unwind, backtrace, tail calls, the depth cap |
| B. 8-byte slots (`v128` in two) | half the slot traffic | `pub type Value = u128` is public: a MAJOR, and every value path |
| C. superinstructions from the histogram (`load → store`, compare + select) | a few % on `work` | each arm risks placement (§4) |
| D. a compiler (JIT) | wasmtime's class | against `forbid(unsafe_code)` and the size goal (vision.md) |

The safe-Rust interpreter has no computed goto and no guaranteed tail dispatch on stable (MSRV 1.100), which is
where faster interpreters get their next 1.5-2x.

## 6. The options measured (owner, 12-18: "A: calls without recursion", then "start all of the structural options that prove to provide speed gains")

Each built as a spike on top of `8c942d5` and timed against it (wall time, best of 11-21, both orders; the
noisiest runs repeated).

- **A, calls without native recursion: NOT KEPT** (no gain). Two designs: frames on one slot stack with the run
  loop left and re-entered per call (`fib(32)` 200-246 ms vs 187), and one loop owning the frame switch (209 vs
  189; the loops 4-7% slower too: more live state in the loop). A call's ~19 ns is not the native call: it is
  the work both designs share (the depth check, the frame charge, laying out and zeroing the frame, the
  argument and result copies).
- **C, superinstructions: KEPT, `fe68918`** (`regs::fuse`): `add` then a load from the sum, and a load then a
  store of the loaded value (memory 0, offsets under 2^32), fused when nothing jumps to the second op, which stays
  in place for a trap's offset. `work` −2..−5% (164-168 vs 172-177), the rest level. Two more pairs (shift then
  add, add-immediate then load) added nothing on `work` and cost the loops 1-4%: dropped. Test `fused_pairs.rs`
  (offsets measured on `8c942d5`; it fails when the step to the second op is removed); gate green (725 tests),
  spec 64,603 / 0 / 0, `exec-diff` against `8c942d5`: 600 modules, 2,883 calls, 0 differences.
- **B, 8-byte slots: PROVED** by a spike (not kept): bodies using only the hot integer ops ran on a copy of the
  loop with `u64` slots, converting at calls. vs `8c942d5`: `sum` −16%, `ldst` −10%, `fib(32)` −15%, rust `fib`
  −5..−9%, `work` −1..−5% (few of its bodies qualified). The same small loop on 16-byte values was SLOWER than
  today's (`sum` 1,454 vs 1,210), so the width is the gain, not the smaller loop.
  **BUILT 12-18 (owner: "start building B"), `eb5bf4a`:** no public change: `Value` stays `u128` at every
  API; only the register machine's slots narrow. `regs::Slot` (for `Value` and `u64`), `run` picks
  `run_s::<u64>` or `run_s::<Value>` by `Lowered.narrow`: one loop, compiled twice; the helpers are generic,
  converting at a call (`Slot::call_with`, `put`, `results`), the generic op, an exception. Found while
  building: not only `v128` is wide: a host reference (`HOST_TAG` 1<<64) and an externref wrapper (`EXTERN_TAG`
  1<<65) sit above 64 bits. So the rule (`narrow_fits`) is a WHITELIST: params, locals, results all i32 / i64 /
  f32 / f64, and every instruction is control without a typed select or exceptions, locals, `drop`, untyped
  `select`, loads / stores / constants / numeric ops (opcodes 0x28-0xc4, 0x129-0x134), the four bulk memory ops,
  and calls, `call_indirect`, the two tail calls, block types and globals only when their types are numbers.
  Anything else stays wide. A narrow frame is charged 8 bytes a slot (contract v50 charges what a frame holds).
  vs `fe68918` (CPU time, min of 9-15 runs, A/B/A/B): `fib(32)` −15%, `ldst` −9%, `work` −8%, `sum` −4%,
  rust `fib` level; the spike's `sum` −16% was its small loop. CLI +21 KB (1,343,488 B, +1.6%). Tests:
  `narrow_slots.rs` (64-bit values across every boundary; an externref above 64 bits across narrow calls),
  unit tests (every op the ranges admit has a numbers-only signature in the definitions, 173; which bodies of a
  module run narrow); `operand_stack_growth.rs` grown to 600 values (300 fit in 4 KiB at 8 bytes). Gate green
  to the publish dry run (dirty tree), spec 64,603 / 0 / 0, `exec-diff` against `fe68918`: 600 modules, 2,842
  calls, 0 differences (core and `--all-features`), web-check, headers, privacy clean.
- **D, a JIT: skipped by the owner (2026-12-18)**, to come back to only if nothing better is found. The routes
  weighed: a JIT dependency such as Cranelift (native speed; its unsafe code still runs, a large dependency against
  the size goal, no wasm32 or wasmrt-web); AOT to C or Rust run as a separate process (native speed, no unsafe code,
  but a toolchain at run time, not a JIT, no use in a browser); closure compilation in safe Rust (fits every rule;
  its gain unmeasured: a possible spike after B, the owner's call).

## 7. Closure compilation (owner, 2026-12-18: "try the closure compilation")

A spike after B (12-18), measured against `eb5bf4a`, **NOT KEPT: much slower**. A narrow body made only of the hot
kinds (arithmetic, compares, branches, loads, stores, the fused pairs, `call`, `return`) became one boxed
closure per op, its slots and immediates captured, the common opcodes (`mul`, `and`, `xor`, `shl`, the
`br_if` compares) chosen at compile time; a loop called the op at `pc` and went where it answered. CPU time,
min of 9, A/B/A/B:
- closures taking `&mut Env` (slots inside), answering `Result<usize>`: `sum` 2.19×, `ldst` 1.51×, `fib(32)`
  1.17×, `work` 1.08× (few of its bodies qualified), rust `fib` level;
- slots passed apart (kept in registers), answering a plain `usize` (the trap set aside): `sum` 2.13×,
  `ldst` 1.64×, `fib` 1.09×, `work` 1.09×.
Why: the `match` loop keeps the slot pointer and the frame's state in registers across every arm and the
compiler sees all of them; each closure is an opaque indirect call that saves and reloads them, so a cheap op
costs a call. The gain other interpreters report is over a stack machine decoding bytes; the register machine
already removed that decode. Reverted; closure compilation is not a route for wasmrt.
