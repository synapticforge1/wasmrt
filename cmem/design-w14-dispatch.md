# W14 design — a dispatch whose hot targets do not depend on code placement

Status: BUILT 2026-12-04 for 5.0.2 (owner: "Do W14 first, then release", after W15 moved `sum` 5-10% by placement): option
B, the hot arms MOVED from the big match (not copied), the numeric ones calling the same `cmp_i32` / `bin_i32` /
`cmp_i64` / `bin_i64` (`#[inline]`); GC get/set in the hot list too. Measured vs 5.0.1 (CPU ms, median of 9): `sum`
-22%, `mem` -25%, struct loop -14%, array loop -15%, `fib` level; placement spread (align 0 / 4 / 6) 1-5% against 9-13%
before. Tests: `the_hot_numeric_ops_compute_what_rust_computes`, `a_trap_in_a_hot_op_reports_its_own_offset`. The
64-byte function flag no longer buys speed (align 0 = align 6): dropped 2026-12-04 (owner: "Drop it"; both hosts measured). The original design
follows. No tracked file was changed while it was a design. All experiments ran in scratch copies
(`git archive HEAD`, own CARGO_TARGET_DIR) under this directory: `base/`, `fast/`, `fast2/`, `t_*` targets.
Host: win-x64 (x86_64-pc-windows-gnu), nightly-2026-11-04 (pinned), opt-level "s", LTO, 1 CGU.

## 1. The problem, with numbers
W9: bench `sum(n)` moves up to 12% with placement; `-align-all-functions=6` (in `.cargo/config.toml`) took +3-4%.
Re-measured today on HEAD (interleaved, median of 5, 10M, Mops/s; spread within a column ~5-8%):

| variant (all with function align 6 unless noted) | bench 10M | wasmrt.exe | wasmrt_capi.dll |
|---|---|---|---|
| HEAD (`-align-all-functions=6`)            | 419 | 1,072,640 | 701,440 |
| + `-align-all-nofallthru-blocks=6` (jump targets, 64 B) | 469 (+12%) | 1,502,208 (+40%) | 999,936 (+43%) |
| + `-align-all-nofallthru-blocks=5` (32 B)    | 455 (+8%)  | 1,257,984 (+17%) | 829,440 (+18%) |
| + `-align-loops=64`                          | 424 (noise) | 1,087,488 (+1.4%) | 712,192 |
| + `-align-all-blocks=6` (every block)       | 313 (-25%: padding is executed) | 2,788,864 | 1,878,016 |

So W9's 12% is reproduced by aligning the *non-fallthrough* blocks (jump-table and branch targets) and by nothing
cheaper as a flag. -align-loops does nothing: the hot loop is the Wasm loop, interpreted, not a native loop.

## 2. What makes the hot path placement-sensitive (read from `interp.rs`)
- `run` (3239) is one `while pc < ir.len() { match instr.op {...} }` of ~84 explicit arms plus `_ => exec_numeric`.
  Single indirect jump (jump table) at the top; every arm ends by jumping back to it. Many cold/heavy arms
  (GC, EH, SIMD, atomics, calls) sit in the same function and in the same table as the hot ones.
- **Numeric ops are dispatched two or three times.** `Op::I32Add` etc. have no arm in `run`: they fall to `_`, which
  calls `exec_numeric(frame, op)` (a second `match op as u16` with range arms, 0x6a..=0x78), which calls
  `bin_i32(op as u8, ..)` / `cmp_i32` (a third switch on the same byte). Loads/stores: `run` arm -> `exec_memory`
  (second match) -> `load_bytes`. In `sum`, i32.ge_s and i32.add (3 of 13 ops per iteration) pay this: extra
  switches (inferred from the source, not confirmed in the disassembly) whose targets land wherever the linker put them.
- The hot targets are small blocks (push/pop on a `Vec<u128>` with capacity checks, `pc += 1`) scattered through a
  ~10 KB function; the 64 B alignment of their *entry* is luck, which is why block alignment (§1) removes the lottery.
- The loop is a closure so `pc` stays in a register (comment at 3248); do not disturb that.
- Instruction size (32 B): not examined as a cause; not measured.

## 3. Options
**A. Block alignment by flag (`-align-all-nofallthru-blocks=6`).** Measured: +12%, +40% size. Zero code risk, MSRV-neutral
(an LLVM flag, repo builds only like W9). Rejected on size (W9's reason stands). 32 B variant: +8% for +17%: still
a poor trade for the "small" axis.

**B. A small hot dispatch ahead of the big match (stable Rust, ordinary code). RECOMMENDED.** Put the ~40 ops that
dominate real code in a first `match` that does the whole job and `continue`s: local.get/set/tee, i32/i64 const,
i32 add/sub/mul/and/or/xor/shl/shr_s/shr_u and the 10 compares, i64 add/sub/and/or/xor/mul, extend/wrap,
i32/i64 load/store (-> `exec_memory`), br, br_if, drop. Anything else falls to the existing big match unchanged
(cold, GC, EH, calls, SIMD, `exec_numeric` for the rest). The hot match is a short jump table of tiny arms with the
operation inlined: one dispatch per op, no second/third switch. Cost: ~3 KB of code. No behaviour change by
construction if each hot arm is a verbatim copy of the existing semantics (see §6). Stable-feasible, MSRV 1.100.
Measured (§4): fast pre-match +11% on `sum`, +15% on a store/load loop once memory and i64 ops were included.
Risk: ops that miss the hot match pay one extra (well predicted) dispatch; first cut (no shl/i64/load) was 4% SLOWER
on a memory loop (2,914 vs 2,750 ms) — the hot list must be chosen from profiles, not guessed.
Follow-up if accepted: deduplicate by making `exec_numeric` call the same inline helpers, so semantics live once.

**C. Cold arms out of line (`#[cold] #[inline(never)] fn run_cold(..) -> Result<usize>`).** The ~50 heavy arms move to a
function returning the next pc; `run`'s match shrinks to ~35 arms. Same effect as B, achieved by deletion rather than
addition, and it also shrinks `run`'s frame/spills. Needs `pc_out`, `tail_out`, `depth`, `store`, `ctx`, `frame` threaded
(7 values), a big mechanical move of 51 `return Err` sites' worth of code, and the calling convention may cost the
cold ops ~5-10 ns. NOT measured (too large for a scratch cheap-test). B is the cheap approximation of C; do C only if B
leaves a measurable hot-match cost.

**D. Superinstructions** (`local.get a; local.get b; i32.ge_s; br_if` etc. as single decoded ops). The `sum` loop is 13
ops/iteration; fused it would be ~5, so a 2x gain on exactly this benchmark — and on canonical loops only. Needs a
decode-time pass (lazy decode per function), pc remapping for `end_of`/`else_of`/label targets, and trap backtrace
`offset` handling; every Wasm-visible behaviour (trap pc, fuel if any) must stay identical. Large, optional, not a
placement fix: it removes dispatches instead of making them robust. Not measured. Keep as a later item.

**E. Threaded / tail-call dispatch.** `become` (explicit tail calls) and `#[rustc_align]` are nightly-only; the repo
pins a nightly but declares MSRV 1.100, and `cargo install` users build on stable. A function-pointer-table loop on
stable gives one indirect call per op (no better than the jump table, plus call overhead). Rejected for now.

## 4. Measurements (win-x64, interleaved A/B, medians, this machine's spread 5-8%, rising late in the session)
Sources: `fast` = hot pre-match v1 (locals, i32 const/arith/compare, br/br_if/drop); `fast2` = v1 + i32 shifts, i64
arith, extend/wrap, i32/i64 load/store. Sizes: wasmrt.exe / capi.dll bytes.
- Sizes: HEAD 1,072,640 / 701,440; fast 1,075,712 / 704,000 (+0.29% / +0.37%); fast2 1,075,712 / 704,000 (same to
  the byte: PE section rounding; ~+3 KB of code).
- bench 10M (median of 7): HEAD 420, fast 467 (+11%), nofall64 465. 50M: 420 / 469 / 465.
- bench vs placement (median of 5; no function alignment / align 16 / align 32): HEAD 366 / 347 / 365, fast 422 / 427 /
  441: gain +15..+23% at every alignment, and fast's spread across alignments is 421-441 vs 347-366 for HEAD.
  fast WITHOUT the 64 B flag (422) ~ HEAD WITH it (419).
- store/load loop (`wl.wat` `mem(30M)`, wall ms, median of 5): HEAD 2,750; fast 2,914 (+6%, worse: ops miss the hot
  match); fast2 2,348 (-15%); nofall64 2,556 (-7%).
- `fib(32)` (call-bound): HEAD 564, fast 558, fast2 581, nofall64 544: all within noise.
- fast2 placement check (bench, medians of 5 under a noisier machine): 0/4/5/6 B-align: 435 vs 384, 369 vs 344, 350
  vs 376, 407 vs 369. Gain in 3 of 4 columns; align 16 shows -7%, i.e. WITHIN NOISE here (later rounds dropped for
  every variant). Needs a quiet-machine rerun before approval (§7).

## 5. Recommendation
Adopt **B** (hot pre-match, wider list than v1), keep `-align-all-functions=6` for now, and re-judge whether the flag is
still needed after B lands (v1 without it equals HEAD with it, so dropping it would give back +3.6% of size).
Expected: +10-15% on tight integer/memory loops, ~0 on call-bound code, +0.3% size, no tests changed. Do not do A.
Hold C and D as follow-ups; C only if profiling shows the big match still costing.

## 6. Tests and gates that would guard it
- `cargo test --workspace` (657/0/1 baseline) + the spec suite carry-forward (S2 64,603/0/0): the hot arms must be
  semantically verbatim; any divergence shows in the spec numeric/memory/br tests.
- New differential test: for every op in the hot list, run random operands through the hot arm and through the old
  path (`exec_numeric` / `exec_memory`, kept for cold use) and compare results and traps (i32.div excluded from hot
  list: it can trap; load/store keep going through `exec_memory` so bounds traps are unchanged).
- Trap-backtrace test: a trap inside a hot-listed loop reports the same pc/offset as before (`pc_out` semantics).
- Miri (both OSes, existing gate) and the gate's clippy on both OSes.
- bench gate: the interleaved A/B script (`ab.sh`) with `sum`, `mem` and `fib` — accept only if `sum` and `mem` are
  >= +5% and `fib` is within -3%, medians of >= 7 rounds, on a quiet machine. Record sizes (CLI, DLL) before/after.
- Size gate: wasmrt.exe and capi.dll must grow < 1%.

## 7. NOT known yet
- Quiet-machine confirmation: the machine was loaded in later rounds; the 15% mem and 11-18% sum figures are medians of
  early rounds and could shrink. Line numbers/order inside the match can themselves move placement; B reduces but does
  not prove the removal of the lottery (a perturbation sweep over ~10 unrelated code shifts is needed).
- Linux-x64 numbers (not measured at all; LLVM may lay out the tables differently).
- The best hot-op list on real programs (profile a few wasm corpora: rustc-compiled, wasi-libc, the spec tests); the
  list above is from two micro loops. Float ops, i32.div/rem, `call`, `global.get/set`, `select`, `block/loop/end`
  were not in the hot match; `end`/`block`/`loop` (label pushes) are probably worth it.
- Whether C (cold out of line) adds anything beyond B; whether D (superinstructions) is worth its decode-time cost.
- Whether the 64 B function flag can be dropped (needs the same sweep on both OSes plus the CLI `sum(5e7)` figures).
- Win-x64 `wasmrt_capi.dll` hot-loop speed was not timed, only sized (same `run`, so assumed same).
