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
  ✅ H47 step 3 decided (owner, 2026-12-02): (a) the GC heap stays out of the byte budget, (b) "ever made, not held
  at once" written in the Rust doc, `wasmrt.h`, `--help`, README, CHANGELOG (uncommitted; under `crates/`, so in
  the review of `e08f269..`), (c) no collector. Answered on H47; the workspace closes it once both have released.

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
  0 / 0 (floor patch: no corpus module reaches either limit). ✅ Reviewed: `Review complete: e08f269`, all five
  classes EMPTY, the full suite PASSED on win-x64 and linux-x64. ✅ wazmrt answered C62 (2026-12-02): v46 written
  and built — but only in its working tree (pushed `main` `935f03b` is at v45). 16 shapes agree in words and offsets
  on wasmrt, wazmrt (that tree, built in a copy) and wasm-tools 1.263. ✅ v46 pushed by wazmrt (`786ff17`) and
  MIRRORED 2026-12-02: three files changed (interop.md, -security.md, -changelog-1.md), only the v46 text; 12 / 12
  sha256-equal. Run on both (wasmrt `e08f269` release, wazmrt `786ff17` built in a scratch clone) and wasm-tools
  1.263: depth 63 / 64 (also in a rec group), 100 / 101 defined memories, 99 + 1 / 100 + 1 / 101 imported — the same
  verdict, words, offset and exit code on all three. Next: the owner's "release" 5.0.0. wazmrt's two verdict notes (C62, 2026-12-02) compared and
  answered there: memory limits as u64 SAME; a final supertype or a non-matching subtype is refused by wasmrt at
  validation as "invalid module: SubType" (no offset), by wasm-tools at decode at the rec group in its own words, and
  final-and-too-deep is named by depth here, by final there. Words only, same verdict. Moving these to decode: owner.

- **W13 — the declared-supertype refusals at decode, in wasm-tools' words** (owner, 2026-12-02: "wazmrt already
  moved the subtype refusals in to decode to match wasm-tools, we should follow suit"; for 5.0.0). BUILT, committed `5446c21`.
  A final supertype, a mismatch, and the four custom-descriptors link rules were `ValidateError::SubType` at
  validation, no offset; a forward `describes` was `InvalidDescriptor`. Now `DecodeError::BadSubtype(words)` at the
  rec group, in wasmparser 0.263's words and order (read in its `canonical.rs`): per group, multiple supertypes;
  per member, a supertype not before it, a forward describes; the group read, per member, final, match, depth (the
  depth moved here from the pre-scan), the links. A pre-scan failure in a later group is HELD until the groups
  before it are checked. Matching while a group may still hold a too-deep chain uses jump pointers (O(log) per
  question): a 783 KB group, 10,000 fields against a 100,000-long chain, decodes in 0.03 s (wasm-tools 1.1 s). One
  definition of the rules (`validate.rs` `super_fault` / `descriptor_fault`, generic over `TypeSpace`); the
  validator keeps its copy for a hand-built `Module`. Not adopted: wasm-tools' "sub type with descriptor must have
  super type with descriptor" — `descriptors.wast` asserts the opposite (divergences.md). 20 shapes agree with
  wasm-tools 1.263 in words and offset; 8 mutants each fail a test. Checks (win-x64): workspace 657 / 0 / 1, clippy
  (both OSes), gate 21 / 22 (the dry run refuses a dirty tree), C-ABI gate, v4.1.0's tests, S2 64,603 / 0 / 0,
  carry-forward v4.1.0 0 / 0 (floor patch). Surface +1 (`DecodeError::BadSubtype`), re-baselined in its own commit `afd4e11`.
  ✅ Reviewed 2026-12-02 (`review-w13`): B1, B2 fixed in `b376948` — a type index past its rec group and the
  descriptor clause rules now also at decode, in wasm-tools' words and order (23 shapes agree); "same finality" not
  adopted (divergences.md); full suite PASSED on win-x64 and linux-x64, Miri both. `Review complete: b376948`.

- **W9 — item 9's cost on compute-bound runs** ✅ RESOLVED 2026-12-02, `5446c21` (was: an open measurement): with lazy decode,
  compute-bound runs measured 2-6% slower than the build before it (best of 11 on a loaded machine), and the bench's
  call-free steady loop showed a similar dip (best 371-377 vs 387-396 Mops/s, means even), so the cause looks like
  code layout rather than the per-call check (W5, "ITEM 9 BUILT", in the gitignored
  `cmem/local/review-issues-archive.md`). 4.0.0 as a whole is faster than 3.0.0 (steady 322-404 vs 271-283 Mops/s).
  ✅ RESOLVED 2026-12-02 (owner: "research and fix item W9 before our release"; "Yes, 64-byte"): CODE LAYOUT, not
  item 9. Bench built at `2a12736` (parent), `b07224e` (item 9) and the tree, each from `git archive` in its own
  target dir, interleaved rounds (medians, win-x64): unaligned 397 / 378 / 391 Mops/s at 10M — item 9 looked 5%
  slower; every function AND branch target aligned to 64 B: 393 / 394 / 447; functions only at 64 B: 378 / 375 / 408.
  So item 9 costs nothing; the parent's 397 was a lucky placement, and the tree loses up to 12% to placement. Only
  aligning ALL functions removes the lottery: `run` alone 383 vs 382 (no gain), 32 B 371 vs 390 (still a lottery),
  every branch target +42% size. FIX: `-C llvm-args=-align-all-functions=6` for the x86-64 hosts in
  `.cargo/config.toml` — bench +3-4%, CLI `sum(5e7)` 1,735 → 1,545 ms, `fib(30)` 189 → 182 ms; CLI 1,033,728 →
  1,071,104 B (+3.6%), DLL 671,744 → 698,880 B (+4.0%). Reaches repo builds only (`cargo install` reads no config;
  `#[rustc_align]` is nightly-only). The 12% that full block alignment shows is still on the table (a dispatch
  design question, not 5.0.0's).

## To relay — wasmrt cannot write there

- **R1 — binaryang** ✅ DONE 2026-12-02, `5446c21`: wasmrt and binaryang 2.2.0 agree on all 6,860 judgements; naming differences remain
  in D1: `select.t` (0x1c) and the `null` forms of `ref.test` / `ref.cast` / `ref.cast_desc_eq`.
  ✅ Relayed as workspace letter **C52** (owner, 2026-11-25; workspace `1c281d5`): does D1 intend its four spellings,
  and is the encoding D1's unique key? ✅ binaryang answered 2026-11-27: yes, all four are intended; yes, the
  encoding is the key; counting the four as a MATCH on D1's spelling is right (the key rule lands in D1 data 1.0.2).
  ✅ DONE 2026-12-02 (owner: "close R1/C52 if completed", then "before" 5.0.0): the D1 check compares on D1's
  spelling (`definitions_check.rs` `d1_label`: 0x1c is `select`, a nullable test / cast is `<op> null`), the four
  KNOWN entries removed. Gate test passes; four mutants each fail it (no select arm, no nullable guard, the null arm
  missing `ref.cast_desc_eq`, an old KNOWN entry put back: stale). C52 closed. In 5.0.0, after its review.
- **R2 — wasmtk:** about ten generated `tests/wasi/wasm_wasi_bundle/**/*.wat` modules `throw 0` with no tag
  declared (`dynrt_eval_bundle/main_*.wat`, `sharedheap_bundle/main_wasic.wat`): a generator defect that
  wasm-tools and wasmrt both refuse (found by `scripts/wat-corpus.ts`, 2026-10-24).
- **R3 — wazmrt (an observation, not a contract row):** `0edbc5c` built `-Doptimize=ReleaseSmall` from a
  scratch `git archive` (2026-10-27) failed wazmrt's size gate: `wazmrt.lib` 1,075,426 vs ceiling 1,075,310
  (+116). Cause unmeasured (a guess: a static library records object paths). Relay through the owner.
- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
