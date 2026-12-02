# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-01. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

- **W11 — H47 steps 1 and 2, BUILT and COMMITTED 2026-12-01 (`0574d39`, surface `c6e0652`), for 5.0.0** (owner: "yes", "commit"). Step 1: `max_memory_bytes`
  is ONE budget per defining instance — memory bytes + `TABLE_ENTRY_BYTES` (8) × table entries — at instantiation
  and both grows (`Pools::mem_owner` / `table_owner` / `budgets`, `budget_bytes`); `max_table_elems` kept on top.
  Step 2: `ResourceLimits::max_gc_bytes` (default 256 MiB, AGREED by wazmrt in C61, contract v43), notional size =
  `GC_HEADER_BYTES` (8) + `gc_storage_bytes` widths, per store; `gc_admit` checks a guest-sized array BEFORE its
  elements are built (a 2^30 `array.new` asked for 16 GiB first). CLI `--max-gc-bytes` (the twelfth guest-position
  name), C ABI `wasmrt_config_set_max_gc_bytes`. Tests: `memories_and_tables_share_one_byte_budget`,
  `the_gc_ceiling_counts_notional_bytes` (both fail inverted), `a_huge_array_is_refused_before_it_is_allocated`;
  the C57 test's budget given its tables' 80 bytes. Checks (win-x64): workspace 650 / 0 / 1, clippy win + linux,
  no_std, C-ABI gate (76 symbols), S2 64,603 / 0 / 0, carry-forward v4.1.0 0 / 0, Miri. Surface: 7 additions
  (a field on `ResourceLimits` → MAJOR) — re-baselined in `c6e0652`. CHANGELOG, README (flags, Breaking
  Changes row), header, security-model. ✅ 2026-12-01: wazmrt agreed (C61, closed), built the same
  (`bf0b28e`), both run on the same modules; contract v45 mirrored. Next, before 5.0.0: ✅ the review over `v4.1.0..`, complete at `cb41a89` (H1 fixed: running
  budget totals; both platforms run), merged to `main` (`bf45ce5`). Next: a release on the owner's word.

- **W12 — letter C62 (wazmrt → wasmrt), AGREED 2026-12-01 (owner: "yes, agree"):** refuse at DECODE subtype depth
  past 63 and more than 100 memories (imports included), in wasmtime's words and offsets. Measured on `d1ab0d2`
  (win-x64, wazmrt's `cmem/probes/c62-depth-memories.ts`): validation time is depth × checks (depth 100,000 ×
  200,000 calls, 2.4 MB: 21.2 s release, silent); 3,000,000 empty memories (6 MB) peak 263 MB validating, 445 MB
  instantiating. So the 2026-11-24 study's "protects nothing" (CHANGELOG 3.0.0; contract §3.7b) was wrong for both.
  🔒 Owner 2026-12-01: "it should go in before" 5.0.0. ✅ BUILT and committed (`3cb1b84`, surface `2b2c562`, on `main`, pushed 2026-12-01): `limits::MEMORIES` / `SUBTYPE_DEPTH`,
  `DecodeError::SubtypeTooDeep { depth }`; words and offsets equal wasm-tools 1.263's on 11 shapes (chains alone and
  in one rec group, 200 deep; memories defined, imported, mixed); `wasmtimes_implementation_limits` pins them, and
  each of the 3 checks disabled fails it. The probes are refused in 0.02-0.04 s. CHANGELOG, README row, limits.rs
  doc. Surface +2, re-baselined in its own commit. Checks (win-x64): gate 21 / 22 (the dry run refuses a dirty
  tree), workspace 654 / 0 / 1, clippy, C-ABI gate, v4.1.0's tests 89 / 0, S2 64,603 / 0 / 0, carry-forward v4.1.0
  0 / 0 (floor patch: no corpus module reaches either limit). Next: a review of the W12 diff; wazmrt's v46 mirrored.

- **W9 — item 9's cost on compute-bound runs, unexplained** (an open measurement, not a defect): with lazy decode,
  compute-bound runs measured 2-6% slower than the build before it (best of 11 on a loaded machine), and the bench's
  call-free steady loop showed a similar dip (best 371-377 vs 387-396 Mops/s, means even), so the cause looks like
  code layout rather than the per-call check (W5, "ITEM 9 BUILT", in the gitignored
  `cmem/local/review-issues-archive.md`). 4.0.0 as a whole is faster than 3.0.0 (steady 322-404 vs 271-283 Mops/s).
  Next, if the owner wants it: measure on a quiet machine, then try the layout.

## To relay — wasmrt cannot write there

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
- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
