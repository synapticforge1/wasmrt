# W16 design — where the interpreter's time goes, and what would make it faster

Status: ITEMS 1-5 BUILT AND MEASURED (§5), 2026-12-04; item 6 awaits a design. Findings and recommendations, 2026-12-04, for the owner (owner: "figure out where the extra slow down occurs,
then recommend methods to optimize or refactor the code"); prompted by letter C65 (rsxtk: compute 6-57x slower than
wasmtime). Nothing in the tree changed. Profiled at `85d2840` (5.0.3 + the below-floor notes).

## 1. How it was measured

- rsxtk's workloads, rebuilt from the letter's source: `sum.wat` (`sum(n)`, 14 ops a loop iteration), `work.rs` (sort,
  `HashMap`, `format!`; `wasm32-wasip1`, opt-level 3, 100,800 B), `fib.rs` (`fib(27)`, 69,023 B). Outputs equal rsxtk's.
- Profiler: samply 0.13.1 (installed with `cargo install` in WSL, owner: "yes install the software"; WSL's
  `perf_event_paranoid` set to 1 with `wsl -u root`, owner's choice; it resets when WSL restarts). 4 kHz sampling of
  the `wasmrt` CLI built with line tables (`strip=false`, `debug=line-tables-only`; codegen unchanged) in a WSL
  clone, at opt-level "s" (shipped) and 3. Addresses resolved with `addr2line -i` to the innermost source line.
- Timings: win-x64, process CPU time, median of 9 interleaved rounds.

## 2. Where the time goes

`sum(5e7)`, opt-level "s", 5,987 samples in wasmrt (the first `interp.rs` line in each sample's inline chain):

| share | what | source (`interp.rs` at `85d2840`) |
| ---: | --- | --- |
| ~60% | **dispatch**: the `match instr.op` jump (33%), the loop test and instruction fetch (15%), unattributed jump-table code (~12%) | 3326, 3279-3280 |
| ~15% | **operand stack**: `Vec<u128>` push (capacity check, 16-byte write) and pop (`unwrap_or`) | 2812, 2817 (`Frame::push` / `pop`) |
| ~8% | **branches**: `Frame::branch` (label lookup, `copy_within`, `truncate`, the back-edge tick), out of line | 2878-2907 |
| ~6% | locals: `local_index` (an `Imm` tag check) plus the bounds-checked `locals.get` | 4496, 3350, 3358 |
| ~4% | an `Imm` tag re-check merged by the compiler | 4615 |

`work.wasm`, opt-level "s", 2,313 samples: dispatch ~45%; **memory access ~17%** (`load_bytes` 9.9%, `store_bytes`
4.5%, `pop_mem`, and `exec_memory`'s SECOND `match` plus its `Imm::Mem` check); operand stack ~12%; numeric ops
outside the hot match (`exec_numeric`, `bin_i64`) ~3%; calls ~3%.

**At opt-level 3** the compiler inlines `load_bytes` / `store_bytes` / `exec_memory` into the loop (work: 87.5% in the
loop closure, no `load_bytes` frame) but still calls `branch` out of line (11% of `sum`).

Per op: `sum` runs 14 ops an iteration at ~26 ns, so **~1.9 ns (~8 cycles) an op**, most of it the dispatch jump.
Every op goes through one indirect jump, so the branch predictor has a single site to learn the whole program's op
sequence from. It mispredicts often, and each miss costs ~15-20 cycles.

## 3. Measured: the opt-level (rsxtk's addendum, confirmed on wasmrt's own CLI)

| build of the `wasmrt` CLI | size (win-x64) | `sum(1e7)` | Rust `fib(27)` | Rust sort + map |
| --- | ---: | ---: | ---: | ---: |
| opt-level "s" (shipped) | 1,046,528 | 281 ms | 31 | 531 |
| opt-level 3, everything | 1,285,120 (+22.8%) | 266 (−5.6%) | 31 | 406 (−23.5%) |
| **opt-level 3 for `wasmrt-core` only** | **1,217,536 (+16.3%)** | **250 (−11.1%)** | 31 | **391 (−26.5%)** |

(An earlier round: "s" 266 / 31 / 484, 3 234 / 31 / 375. The machine's spread is ~5%.) An embedder such as rsxtk
already gets opt-level 3, because a dependency is built with the embedding crate's profile. The "s" only applies to
wasmrt's own binaries.

## 4. Recommendations, by gain for the effort

All are stable Rust with `forbid(unsafe_code)` kept, and each is measurable with the same workloads. Gains are
estimates from the profile shares above, not measurements.

1. **opt-level 3 for `wasmrt-core` in wasmrt's own release builds**: `[profile.release.package.wasmrt-core]
   opt-level = 3` in `Cargo.toml`. Measured −11% `sum`, −26% `work`, +16% CLI size (the DLL is not measured yet). One
   line, no code. It trades against the "small" axis, so it is the owner's call. It changes nothing for embedders.
2. **Memory loads and stores done in the hot arms** (not through `exec_memory`'s second `match`). One bounds check,
   then `u32/u64::from_le_bytes` on a fixed-size array rather than the byte loop, with `#[inline]` helpers. This
   recovers at "s" most of what opt-level 3 gains on `work` (~10-15% there). Small, local, and W14's pattern.
3. **`br` / `br_if` / `block` / `loop` / `end` without the runtime label stack** (the perf ladder's rung A.5,
   "partial-eval"). Validation knows each branch's target and the operand-stack height there, but neither is recorded
   today (`Decoded` keeps `end_of` / `else_of` only). Recording at decode a branch's target pc, its arity and the
   height to cut to would let the run loop skip the label stack. `block` / `loop` / `end` then cost nothing, and `br`
   becomes a `copy_within` plus `truncate` with no `Label` push or pop. Exceptions (`try_table`, legacy `try`) still
   need handler records, kept beside the code rather than on a per-iteration stack. ~8-12% on loops. Medium effort:
   it touches decode, the trap pc and the exception unwinder; the spec suite guards it.
4. **The operand stack as a pre-sized slice with a height index** rather than `Vec::push` / `pop`. Validation can
   compute each function's maximum stack height (it tracks the height, but does not record the peak today; adding that
   is part of this item). Then allocate once per frame, and a push becomes a bounds-checked store with no capacity
   branch. ~5-10%. Medium-small effort.
5. **Superinstructions for the commonest pairs** (rung A.5): `local.get`+`local.get`+binop, `local.get`+`i32.const`+
   `i32.add`+`local.set`, compare+`br_if`. `sum`'s 14 ops become ~6. Dispatch is ~60% of the time, so this is the
   largest lever in the interpreter as it stands (~30-40% on tight loops, less on `work`). Medium-large effort: fusion
   at decode, and a trap's offset and the back-edge tick must stay exactly as they are (the contract's iteration
   unit).
6. **Register machine** (rung B): locals and temporaries addressed by slot, no operand stack. Typically 2-3x over a
   stack interpreter. A rewrite of `run` and the decoder, best taken after 3-5 show what is left.
7. **Not recommended now:** `Value = u128` → `u64` slots (16-byte stack traffic halves, but every SIMD path changes;
   measure after 4); threaded or tail-call dispatch (`become` is nightly-only; MSRV 1.100); a JIT (the owner's
   decision once A.5 and B are measured, `vision.md`).

**Suggested order:** 1 (decision), 2, 4, 3, then 5. On these estimates 2-5 together roughly halve tight-loop time
(`sum(1e7)` ~260 → ~130 ms). That closes some of rsxtk's gap, not all of it: wasmtime runs compiled code (~0.3 ns an
op).

## 5. Built and measured (owner, 2026-12-04: "I want all items that increase the speed of the wasm runs")

Each item was built alone and timed against the build before it (win-x64, process CPU time, median of 9
interleaved rounds, `scratchpad/c65/ab.ps1`; the machine's spread is ~5%, so a change under that is level).

| item | what was built | measured |
| --- | --- | --- |
| 1 | `[profile.release.package.wasmrt-core] opt-level = 3` | `sum` −11%, sort + map −26%; CLI +16% |
| 2 | one hot arm per load and store, `mem_load::<N>` / `mem_store::<N>` (fixed-size arrays, one bounds check) | load/store loop −11%, `sum` −6% |
| 3 | not built as described: tried as in-place top-two / top-one stack ops; **no gain, reverted** | level |
| 4 | shrunk to its fast path: `branch` `#[inline]`, arity 0 only truncates (label tables not built: `branch` ~3.5% after) | `sum` −4%, load/store −3% |
| 5 | superinstructions, below | `sum` −8%, load/store −6%, struct −7%, sort + map −4% |

**Item 5 as built.** `Op` cannot carry new variants: `definitions.ts` requires every one to be a D1 instruction
(H10). So a side table, `Decoded::fused`, one byte an instruction, marks a `local.get` that starts
`local.get; local.get | i32.const | i64.const; BIN` (BIN = a non-trapping i32 / i64 arithmetic or compare op),
optionally followed by `local.set` or `br_if`. The hot `local.get` arm reads the byte and, when set, runs the whole
pattern from the absorbed ops' own immediates (they stay in `ir`, so indices, branch targets and trap offsets do not
move). A taken fused `br_if` branches from the `br_if`'s index, so its back-edge tick and any trap report the
`br_if`'s offset (test `a_fused_br_if_traps_at_its_own_offset`, which fails when the branch runs from the
`local.get`). A variant that put the op in the byte too, to compute with a constant opcode, was **slower** (a 38-way
jump of its own) and was dropped.

**All of 1-5 against 5.0.3:** `sum(5e7)` −26%, load/store −35%, sort + map −31%, struct −14%, `fib(27)` level.
Short of the estimate in §4 (~50% on tight loops): dispatch is still one indirect jump per remaining op, and in
`sum`'s loop the `i64.extend_i32_u` pattern does not fuse. Item 6 (a register machine) is what is left; it is a
rewrite of `run` and the decoder, and comes to the owner as a design first.
