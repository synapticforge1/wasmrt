# Testing

**Definition of done = conformance to the WebAssembly specification on both targets** (native + wasm),
plus the size and speed numbers that decide inclusion. Detail:
`docs/port/06-build-docs-licensing.md`; the test tree layout is in `tests/README.md`.

## The gate today — measured 2026-11-30 (the 4.0.0 review `19ed10d`, and `gate --release` 26 / 26 at the release)

- 🔁 2026-12-17: **25 steps** — `SPDX line in every test, script, example and fixture source` (`headers.ts`, letter
  H49). Run at `1983a77`'s tree (C66 H3 / H4, uncommitted then) on win-x64: 24 / 25, the publish dry run refusing the
  dirty tree as above; `wasmrt-core` 542 unit tests + its integration tests pass, `file_write_streams.rs` new.
- 🔁 2026-12-04: **24 steps** — `no machine path in the built binaries` (`binary-paths.ts`, after the release build;
  review note P1). 🔁 2026-12-02: **23 steps** — `API docs (rustdoc, warnings are errors)` added; it warns when RUSTFLAGS replaces
  `.cargo/config.toml`'s flags. Before: `bun scripts/gate.ts`: **22 steps**, all passed on linux-x64 (a clean clone); on win-x64 21 / 22 with the review
  fixes uncommitted (the publish dry run refuses a dirty tree). `--release` adds 4 (the floor, the CHANGELOG
  section, the `release.md` entry, the review gate). Workspace tests 640 / 0 on win-x64, 640 / 0 / 1 ignored on
  linux-x64. Since 3.0.0's 634, six added, none removed (`git diff v3.0.0..19ed10d`):
  `module_level_refusals_carry_wasmtimes_offset_and_words`, `a_lane_index_past_its_shape_is_invalid_not_malformed`,
  `many_calls_over_many_imports_are_not_quadratic`, `a_start_function_callback_may_use_the_linker_being_instantiated_from`
  (C ABI), `a_body_is_decoded_on_its_first_call_only`, `a_hand_built_body_that_does_not_decode_traps_on_its_call`. S2 64,603 / 0 / 0; Miri PASSED on both.
- 🆕 Since 4.0.0 (W10, `519d947`, win-x64 2026-11-30): workspace **646 / 0** — six more: the summed growth ceilings
  (`the_growth_ceiling_is_summed_over_an_instances_memories_and_tables`,
  `an_imported_memory_grows_against_its_defining_instances_budget`), the live stdin
  (`crates/wasmrt/tests/cli_wasi_stdin.rs` ×3, `with_stdin_and_inherit_stdin_replace_each_other`). S2, Miri, C-ABI gate
  PASSED. 🔁 4.1.0 (released 2026-11-30): **647 / 0 / 1 ignored** on win-x64 AND linux-x64 — the review's B1 added the
  C ABI test `wasi_config_inherit_stdin_gives_the_guest_the_process_stdin` (it re-runs the test binary as a child with
  a piped stdin; ignored under Miri, which cannot spawn); `gate --release` 26 / 26.
- 🆕 Since 4.1.0 (W11, `0574d39`, win-x64 2026-12-01): workspace **650 / 0 / 1 ignored** — three more, H47's ceilings:
  `memories_and_tables_share_one_byte_budget`, `the_gc_ceiling_counts_notional_bytes`,
  `a_huge_array_is_refused_before_it_is_allocated`; the guest-position test lists twelve names. 🔁 The 5.0.0 review
  (2026-12-01): **654 / 0 / 1 ignored** on win-x64 AND linux-x64 — four more: `a_grow_does_not_walk_the_instances_tables`
  (H1), `the_gc_widths_are_the_contracts` (split from B1's test), `the_gc_byte_ceiling_reaches_the_guest` (CLI) and
  `a_gc_byte_ceiling_reaches_the_engine` (C ABI) (B2); S2 64,603 / 0 / 0, Miri 37 + 1 ignored, both platforms.
  🆕 W12 (letter C62, `3cb1b84`, win-x64 2026-12-01): still **654 / 0 / 1** — `wasmtimes_implementation_limits` now
  pins the subtype depth (63) and memory count (100) refusals at wasm-tools' offsets (it used to accept depth 64);
  each of the three checks disabled fails it. S2 64,603 / 0 / 0; carry-forward v4.1.0 0 / 0. 🔁 The W12 review
  (`e08f269`, committed tree): gate 22 / 22, 654 / 0 / 1, S2, floor patch, Miri 37 + 1 ignored on win-x64 AND linux-x64.
  🆕 W13 + R1 + W9 (2026-12-02, `5446c21`, win-x64, with 64-byte alignment): **657 / 0 / 1** (+ `subtype_refusals_in_wasm_tools_words_and_order`,
  `jump_pointers_find_the_ancestor_a_walk_finds`, `a_hand_built_module_is_held_to_the_same_subtype_rules`),
  S2 64,603 / 0 / 0, carry-forward v4.1.0 0 / 0, gate 21 / 22 (dirty tree). 🔁 The review's fixes (`b376948`, B1 / B2:
  11 rows in the refusal table, 2 valid shapes, 3 hand-built cases): 657 / 0 / 1 (count unchanged: rows in existing
  tests), S2 and the floor unchanged, Miri 37 + 1 ignored, on win-x64 AND linux-x64 (WSL). 🔁 5.0.0 (2026-12-02):
  **657 / 0 / 1 ignored** on both; S3 over wasmtk's corpus 0 / 0 (30,023 pairs) against v4.1.0.
  🔁 5.0.1 (2026-12-02, `2801ab0`): **657 / 0 / 1 ignored** on both (the notes' cases are rows in existing tests);
  5.0.0's own tests 90 / 0 against it; S2, S1 / S3 floors patch vs v5.0.0; gate 23 / 23 both.
  🔁 5.0.2 (2026-12-04, `6f3d463`): **665 / 0 / 1 ignored** on both (+ W15's `a_stored_reference_decodes_to_the_value_stored`,
  `an_object_holds_exactly_its_declared_widths`, `every_field_width_reads_back_what_was_written`,
  `array_copy_and_fill_move_whole_elements`, `another_module_reads_an_object_at_the_owners_layout`, H1's
  `many_distinct_wide_host_addresses_are_stored_quickly`, W14's `the_hot_numeric_ops_compute_what_rust_computes` and
  `a_trap_in_a_hot_op_reports_its_own_offset`; `a_huge_array_is_refused_before_it_is_allocated` a `v128` array again,
  B2); 5.0.1's tests 90 / 0; S2, S1 / S3 floors patch vs v5.0.1; gate 24 / 24 both (+ `binary-paths.ts`).
  🔁 5.0.3 (2026-12-04, `a837887`, the alignment flag dropped): **665 / 0 / 1 ignored** on both; 5.0.2's tests 90 / 0;
  S2, S1 / S3 floors patch vs v5.0.2; gate 24 / 24 both.
  🔁 5.1.2 (2026-12-17, `8ea3086`): **694 / 0 / 1** win-x64, **696 / 0 / 1** linux-x64 (+ C66 H3 / H4's and the
  review's tests: table, frame, GC array, file and stdio iovecs, `file_write_streams.rs`, `file_read_streams.rs`,
  the path cap); at `03af21f` the doc example runs: 695 / 0 / 0.
  5.1.1 (2026-12-17, `c5e706d`): the same counts as 5.1.0. 5.1.0 (2026-12-17, `509e4bb`): **685 / 0 / 1 ignored** on win-x64, **687 / 0 / 1** on linux-x64 (unix-only:
  `on_unix_a_stdout_closed_at_start_is_dev_null_as_documented`, `output_sent_to_dev_null_on_purpose_is_a_success`;
  new: `cli_preload.rs` (6), `cli_output_failures.rs`, the W16 trap-offset and superinstruction tests, C66's
  dir-fd, fd_read and frame-charge tests, `wasmrt-web`'s 4 handle and bounds tests); 5.0.3's tests 90 / 0; S2,
  S1 / S3 floors patch vs v5.0.3; gate 24 / 24 both.
- 🔒 Every review starts by rebuilding the C ABI and running its gate (review-process.md §1a, owner 2026-11-30).
- Self-tests: privacy gate 33, review gate 30, bump 14, previous-tests cleanup 9, release record 40, release page 55,
  crates.io 53, versions 23; `licence-copies.ts` checks 6 files in each of 3 crates. Counts in the dated sections
  below are those days' figures, not current ones.

## 🆕 2026-11-19 — the gate runs LOCALLY only; CI tests nothing (workspace letter H37 (e))

🔒 "Every gate, the test suites included, runs locally and is not repeated on GitHub — CI only
publishes" (owner, 2026-11-17). `bun scripts/gate.ts` is run by hand and by `release.ts`; CI's
`checks` job now only reads the version and asks `github-release.ts state`. **New steps:**
`privacy-gate.ts --commits <last tag>..HEAD` (tree, untracked files, commit messages; masked
output), its self-test `check-privacy-gate.ts` (33), and `check-review-gate.ts` (25); `--release` now
checks `release-record.ts notes` + `entry` (the Tested on lines; self-test 40) and `review-gate.ts`
(the review's result) instead of H35's two review paragraphs. The CI annotation code is gone with
CI's run. Linux is no longer exercised by CI: `platforms.md`. Step and test counts in the 2026-11-12
section below are that day's. *Gate run on the adoption tree: see `archive/open-work-to-2026-11-23.md` § State.*

## 🔒 Conformance anchors (owner, 2026-08-11 — the oracle is retired)

**wazmrt is no longer a test anchor.** The two runtimes compete independently for inclusion in wasmtk and
the universalWasmLoader-\* runtimes, so parity with one is not evidence about the other. What answers
"is this correct?", in order of authority:

1. **The official WebAssembly spec testsuite** — 64,603 adjudicated assertions over 288 files
   (2026-10-24, all passed; the corpus moves, so re-run before quoting), vendored
   at `../wasmtk/tests/module/wasm_wast/testsuite-main`. This is the anchor: it is the specification,
   executable. `wasmrt wast <dir>` runs it.
2. **wasmtime's observable behaviour**, for questions the suite does not adjudicate — error wording,
   diagnostic offsets, API shape. ⚠️ **Run the real binary; do not answer from memory about it.** That
   rule was paid for: "what does wasmtime's `Module::new` do" invited a recalled answer, and three lines
   through wasmtime 47 settled it in seconds *and* produced two byte offsets to assert against
   (`best-practices.md`).
3. **The wasmtk WASI corpus** — real compiled guests, which is the only thing that exercises the WASI
   surface end to end.
4. **wasmrt's own tests** — 606 of them (2026-10-24; the current count: the newest `release.md` entry), for the
   internal invariants none of the above can reach
   (handle tagging, store isolation, encoding invariants, the `size_of` pins).

✅ **Tail calls** (`return_call`/`return_call_indirect`) were conformed exactly this way and **landed 2026-08-14** — they were the one
wasmrt-target feature the oracle never covered. That is now simply how everything is done.

*Historical: through T9 the strategy was a split — golden-vector parity Rust↔wazmrt for everything the
frozen oracle implemented, spec-suite-and-wasmtime for tail calls, re-checked whenever
`scripts/check-wazmrt.sh` reported drift. That script is deleted.* ⚠️ **Two punch-list items were false
leads produced by that arrangement** ("the oracle runs this, so our type-checker is wrong" — it was
running an entry point that skipped validation, `best-practices.md` §2.3a). Retiring the oracle removes
the class; do not reintroduce it by reasoning about what wazmrt would do.

## Where the spec testsuite lives (owner, 2026-08-03)

The official WebAssembly spec testsuite is **already vendored locally** — no clone needed:

```
../wasmtk/tests/module/wasm_wast/testsuite-main/
```

**257 core `.wast` files** plus `proposals/` (custom-descriptors 14, threads 4, custom-page-sizes 4,
wide-arithmetic 1) and `legacy/` (4 — the legacy EH encoding: `throw`, `rethrow`, `try_catch`,
`try_delegate`). Mirrored on GitHub at <https://github.com/synapticforge1/wasmtk/tree/main/tests>. The wider
`wasmtk/tests` tree also holds the **WASI corpus** used at T7 and 534 `.wat` files.

This is the **T6 conformance gate**: the `.wast` runner walks these and must reach wazmrt's ~60k-assertion
pass profile. Note `legacy/try_delegate.wast` is expected to fail its `delegate` cases — wasmrt rejects
`delegate` deliberately, matching the frozen oracle (see `known-issues.md`); record it as a known
divergence rather than chasing it.

## Test layers (mirror wazmrt, ported)

- **Unit tests** — port wazmrt's test corpus module-by-module (decode/validate/interp/text/wasi/pin).
  At the freeze wazmrt prints **489/493 pass (4 skip)** — ~216 distinct tests, roughly doubled because
  the `cabi` target re-runs the core tests (see wazmrt `testing.md` "Reading the test count"). Start with
  the LEB accept/reject vectors and the ValType-packing bit ops (pure, high-value).
- **Doc examples run (2026-12-17).** The one `ignore`d example (`Linker`, `linker.rs`) did not compile; it is now a
  whole program (assemble, link, call, assert 42), so a workspace run is N / 0 / **0**, not "/ 0 / 1". No `ignore`,
  `no_run` or `#[ignore]` remains. Under Miri alone, `wasi_config_inherit_stdin…` is skipped (Miri cannot spawn).
- **C-ABI behavior — ✅ BUILT at T8 (2026-08-06).** `tests/c_smoke.c`: compile → instantiate (with a host
  import) → call → read/write memory → global → trap → teardown, plus a foreign-handle rejection. Run
  via `scripts/c-gate.ts`.
- **C-ABI link completeness — ✅ BUILT at T8. `tests/abi_symbols.c`, 74/74 symbols.** Same runner.
- **C-ABI memory safety — ✅ BUILT at T8.** `scripts/miri-gate.ts` runs the whole capi surface under
  **Miri**, including the randomized `lifecycle_fuzz` (wazmrt #22). A normal allocator can't catch a
  double-free/UAF; the detecting allocator is the oracle. Less risk than wazmrt here because wasmrt's
  capi uses **checked value handles**, not a refcount object model — the fuzz still guards
  instance/memory lifetimes, and additionally proves a handle outliving its store is *refused*.
  (ASAN was not needed once Miri was clean; revisit only if a platform Miri cannot model matters.)
- **Conformance gates:**
  - **spec testsuite** — `wasmrt <file.wast>` runs the official corpus (positive + `assert_invalid`/
    `assert_malformed`/`assert_trap`/`assert_unlinkable`). The corpus lives outside the repo (wazmrt keeps
    it on removable media at `wasmtk/tests/module/wasm_wast/testsuite-main`).
  - **wasi-gate** — compile real Zig/C/Rust `wasm32-wasi` guests (`examples/`) and run them through the
    wasmrt CLI asserting exact stdout. A regression fails the build. "A gate that can't fail is
    decoration" — verify it fails on a wrong expected string.

## Method discipline (carry from wazmrt)

- **Diff the OUTPUT (N passed / N failed), not exit codes** — a build that exits 0 while silently
  dropping passes is a regression.
- Benchmark against a **same-session baseline** (`git stash` A/B/A); never compare Mops/s across days
  (~8% run-to-run spread). See `bench/README.md`; engine against engine (CPU time, best and median): `scripts/speed.ts`.
- Each feature slice adds unit tests + a hand-written `.wast` (or corpus gate) + verified zero
  regressions across all build surfaces (`cargo test` / native / wasm, + c-smoke where relevant).
- 🆕 **One execution path since W16 phase 3 (2026-12-18):** every function runs on the register machine
  (`regs.rs`); the stack loop and `WASMRT_NO_REGS` are gone. A change to execution runs `cargo test --workspace`,
  `behaviour-s2.ts`, and `bun scripts/exec-diff.ts --oracle <another wasmrt CLI>` (generated modules run on this
  build and on, e.g., the last release built into its own target directory; needs `wasm-tools`; a difference is a
  defect or a changed wording: read it). Also build without `std` (`--no-default-features --target
  wasm32-unknown-unknown`): `46b20ea` broke it unnoticed. A change touching `wasmrt-web` or the call path's
  stack use: `bun scripts/web-check.ts` (its stack is sized to the call cap, `crates/wasmrt-web/build.rs`).
  A change to WASI's files: `cargo test -p wasmrt-core --lib vfs` (its first test runs one guest on a host and a
  virtual directory, every answer checked) and `web-check.ts --browser <edge or chrome>` (a rustc-built `std::fs`
  guest, `tests/wasi-fs/`, on the runner, in the browser and on the CLI: the same output and files).
- Track binary **size** per artifact as a first-class metric (criterion (c)).
