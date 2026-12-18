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

## 5. What is left: the gap is structural (owner to decide; none started)

| option | what it buys | cost |
| --- | --- | --- |
| A. calls without native recursion (a frame stack inside `run`) | the ~19 ns per call; `fib`, real programs | large: `run`, unwind, backtrace, tail calls, the depth cap |
| B. 8-byte slots (`v128` in two) | half the slot traffic | `pub type Value = u128` is public: a MAJOR, and every value path |
| C. superinstructions from the histogram (`load → store`, compare + select) | a few % on `work` | each arm risks placement (§4) |
| D. a compiler (JIT) | wasmtime's class | against `forbid(unsafe_code)` and the size goal (vision.md) |

The safe-Rust interpreter has no computed goto and no guaranteed tail dispatch on stable (MSRV 1.100), which is
where faster interpreters get their next 1.5-2x.
