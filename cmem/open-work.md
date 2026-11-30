# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-11-30. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

- **W10 — rsxtk's letters C56 and C57, BUILT and COMMITTED 2026-11-30 (`519d947`, surface `2fefdb4`), for 4.1.0** (owner: "yes", then "commit"). C57: `memory.grow`
  / `table.grow` sum the defining instance's memories / tables against the ceiling (`Pools::mem_group` /
  `table_group`, `others_in_group`); tests `the_growth_ceiling_is_summed_over_an_instances_memories_and_tables`
  (inverted: fails), `an_imported_memory_grows_against_its_defining_instances_budget`. C56: `WasiCtx::inherit_stdin()`
  (one read of the process's stdin per `fd_read(0)`, into guest memory), on in the CLI's `wasi` mode; the C ABI's
  `wasmrt_wasi_config_inherit_stdin` was a stub and now works; tests `cli_wasi_stdin.rs` (3; two fail inverted),
  `with_stdin_and_inherit_stdin_replace_each_other`. Checks (win-x64): workspace 646 / 0, clippy win + linux, no_std,
  C-ABI gate, S2 64,603 / 0 / 0, carry-forward vs v4.0.0 0 / 0, Miri PASSED. Surface: ONE addition
  (`WasiCtx::inherit_stdin`) — re-baseline in its own commit; the level is MINOR (4.1.0). CHANGELOG [Unreleased],
  README (stdio, totals). Both letters answered. ✅ The five-class review over `v4.0.0..4254d2e` (2026-11-30,
  branch `review-4.1.0`): B1 (a C ABI test for `inherit_stdin`) fixed in `ded1f7c`, B2 (wazmrt) recorded and
  relayed; re-review EMPTY; full suite PASSED on win-x64 and linux-x64; `Review complete:` at the pushed branch.
  Merged to `main` at `aea3723`. Next: wazmrt's answer to C58 (R7), then 4.1.0.

- **W9 — item 9's cost on compute-bound runs, unexplained** (an open measurement, not a defect): with lazy decode,
  compute-bound runs measured 2-6% slower than the build before it (best of 11 on a loaded machine), and the bench's
  call-free steady loop showed a similar dip (best 371-377 vs 387-396 Mops/s, means even), so the cause looks like
  code layout rather than the per-call check (W5, "ITEM 9 BUILT", in the gitignored
  `cmem/local/review-issues-archive.md`). 4.0.0 as a whole is faster than 3.0.0 (steady 322-404 vs 271-283 Mops/s).
  Next, if the owner wants it: measure on a quiet machine, then try the layout.

## To relay — wasmrt cannot write there

- **R7 — wazmrt: the growth ceilings, summed (letter C58, 2026-11-30).** Run on both: under `--max-memory 64M
  --max-table-elems 1000` a module growing two memories and two tables by 600 each exits 11 on wazmrt 5.0.1 (both
  second grows granted) and 0 on wasmrt with W10 (refused); the controls agree. A ceiling is a contract surface:
  coordinate before 4.1.0 ships. Open until wazmrt answers; wasmrt, its creator, closes it.

- **R6 — wazmrt: mirror the `interop.md` split** (owner, 2026-11-25: "wazmrt will follow suit"). wasmrt's copy is
  now `interop.md` + 11 `interop-*.md` parts, every section moved verbatim (the 12 files rebuild the old file byte for
  byte); the CONTRACT VERSION stays 41 (no row changed). The mirror is complete when wazmrt's 12 files `cmp` equal.
- **R1 — binaryang:** wasmrt and binaryang 2.2.0 agree on all 6,860 judgements; naming differences remain
  in D1: `select.t` (0x1c) and the `null` forms of `ref.test` / `ref.cast` / `ref.cast_desc_eq`.
  ✅ Relayed as workspace letter **C52** (owner, 2026-11-25; workspace `1c281d5`): does D1 intend its four spellings,
  and is the encoding D1's unique key? ✅ binaryang answered 2026-11-27: yes, all four are intended; yes, the
  encoding is the key; counting the four as a MATCH on D1's spelling is right (the key rule lands in D1 data 1.0.2).
  Next, on the owner's word: count them as a MATCH in wasmrt's D1 check, then close C52 (wasmrt is its creator).
- **R2 — wasmtk:** about ten generated `tests/wasi/wasm_wasi_bundle/**/*.wat` modules `throw 0` with no tag
  declared (`dynrt_eval_bundle/main_*.wat`, `sharedheap_bundle/main_wasic.wat`): a generator defect that
  wasm-tools and wasmrt both refuse (found by `scripts/wat-corpus.ts`, 2026-10-24).
- **R3 — wazmrt (an observation, not a contract row):** `0edbc5c` built `-Doptimize=ReleaseSmall` from a
  scratch `git archive` (2026-10-27) failed wazmrt's size gate: `wazmrt.lib` 1,075,426 vs ceiling 1,075,310
  (+116). Cause unmeasured (a guess: a static library records object paths). Relay through the owner.
- **R5 — wazmrt (through "Coordinate", 2026-11-23):** three verdicts changed with a proposal disabled, to match
  wasm-tools and binaryang D2 — without multi-memory wasmrt now refuses `memory.size`/`memory.grow`'s overlong `80 00`
  index and a memarg's memory-index flag; without reference-types it now accepts an overlong `return_call_indirect`
  table index (D2 gates only `call_indirect`'s). The `--features` row is a contract surface: tell wazmrt before release.
  ✅ Relayed with the implementation limits and the refusal wording as workspace letter **C50** (owner, 2026-11-24:
  "relay the changes to wazmrt via the workspace"); open until wazmrt answers and wasmrt, its creator, closes it.
- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
