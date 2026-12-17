# Known Issues — the fixed record

A fixed defect's lasting lesson: its cause, its fix and the test that pins it. Last verified: 2026-11-30.

- OPEN issues and review findings are not here: they live in the gitignored `review-issues.md` (letter H37).
- Everything up to 2.0.2 (the defect log from 2026-07-27, review rounds 1–3 for 2.0.2, R1–R26) is in
  [archive/known-issues-to-2.0.2.md](archive/known-issues-to-2.0.2.md), verbatim; search it by ID.
- The port's intentional divergences: [divergences.md](divergences.md).

## Fixed since 2.0.2 (through 5.1.0)

- **F1 (5.1.0, the full suite on linux-x64):** the unix test expected `>&-` to exit 1; it exited 0. Rust's start-up
  (`sanitize_standard_fds`) reopens a closed fd 0/1/2 onto `/dev/null` read-write BEFORE `main`. Unsafe code (an
  `.init_array` hook) was refused by the owner; a safe check from `/proc` failed healthy runs (Python's
  `subprocess.DEVNULL` is the same read-write `/dev/null`). Decided (owner, contract v52: "we want errors known, and
  described to the user"): not detected on unix, and said so in `--help`, the README and the CHANGELOG. Lesson: a
  unix-only test must run on unix before its claim ships. Test: `on_unix_a_stdout_closed_at_start_is_dev_null_as_documented`.
- **H1 (5.1.0):** a one-line edit made `scripts/gate.ts` a parse error (backticks inside a template literal); it was
  never run after. Lesson: a script edit is checked by running the script.
- **R1 (5.1.0, the release run):** `release.ts` refused the bump: its Cargo.lock guard wanted 3 version lines, but the
  workspace has 4 packages since W19 (`wasmrt-web`). Nothing was pushed; fixed in `4f7401a` (`LOCK_PACKAGES`, all 4).
  Lesson: a hand-typed list is checked against its source. Since the 12-17 review (H1), `release.ts` compares the
  list with `cargo metadata` and refuses a new package, or one not at the new version, by name.

- **B2 (5.0.2):** a test sized in elements stopped testing when the element shrank: under W15 the "huge" `i8` array
  was 4 GiB and allocated in a second, so the test passed with the pre-check removed. Fixed: a `v128` array (64 GiB).
  Lesson: after a storage change, re-run each limit test with its guard removed. Test:
  `a_huge_array_is_refused_before_it_is_allocated`.
- **S1 (5.0.2):** new GC helpers inlined into `run` slowed a loop that runs no GC code (`sum` 4%). Fixed: the storage
  helpers `#[inline(never)]`, then W14's first match. Lesson: time the plain loop after any change to `run`'s callees.

- **L1 (2.0.2):** no published crate carried a licence text — cargo packages only a crate's own folder.
  Fixed: the licence set copied into each crate, held equal to the root by `scripts/licence-copies.ts`.
  🔁 2026-12-02: the gate caught it again — an edit of the root `third_party/LICENSES.md` (`b59dbfb`) without the
  three copies; a reviewer reading the root file alone does not see it. Edit the root, then copy it over each crate's.
- **I9 (2026-11-20):** `prev-tag-tests.ts` let a failed cleanup override its result. Fixed: `removeScratch`
  retries and warns; `scripts/check-prev-tag-tests.ts`.
- **B1 / H1 (2026-11-24):** `array.new_fixed` was bounded by the body's instruction count: two passes refused a
  valid unreachable `array.new_fixed $a 6`, and the per-operand loop made unreachable code quadratic (400 KB
  body: 116 s). Fixed: the loop stops at an unreachable frame's base (0.14 s). Lesson: a bound standing in for
  a proof of termination becomes a verdict. Test: `review_round_one_cases`.
- **if-without-else (2026-11-24):** judged by EQUALITY of params and results; a subtype is valid. Fixed:
  simulated as wasmparser's `visit_end` (params popped against results by subtyping). Same test.
- **C ABI store re-entry (2026-11-25):** each entry point took `&mut` to the store afresh, so a host callback
  calling back into its own store made a second live `&mut` — undefined behaviour, found by Miri on the new
  test, invisible to every other gate. Fixed: the store in a `RefCell`, borrowed per call; a nested use is
  refused. Test: `a_callback_cannot_reenter_or_delete_its_own_store` (run under Miri).
- **Quadratic validation (4.0.0, W5 item 5):** `Module::func_type` walked the imports and cloned the type for every
  `call` validated, so imports × calls was the guest's to choose (20,000 × 200,000: 5.3 s; wasm-tools 0.10 s).
  Fixed: each function's type looked up once per module (`validate::Funcs`). Test:
  `many_calls_over_many_imports_are_not_quadratic` (inverted: 7.96 s).
- **The freestanding build broke (4.0.0, `a7e7d48` → `c0771fd`):** `Box` used in `interp.rs` without
  `use alloc::boxed::Box`; only the `std` build was run before the commit. Lesson: the gate's `no_std` step runs
  before a commit, not after. Caught by the next gate run.
- **The CLI built for WASI could not write a file (4.0.0, W7):** std's `process::id` panics on wasip1, every WASI
  file reports read-only (no permission bits in preview 1), `set_permissions` is ENOSYS. Fixed: `run_tag()` (the
  pid, or a random number from `random_get` on WASI), the permission steps skipped on WASI. Verified under wasmrt
  and wasmtime by hand; no automated test (cargo does not run a wasm32-wasip1 CLI).
- **Growth multiplied the ceiling (4.1.0, letter C57 from rsxtk):** `memory.grow` / `table.grow` compared ONE
  object with the per-instance ceiling that instantiation sums, so N memories held N times `--max-memory`.
  Lesson: a limit enforced at two sites must be the same rule at both — the second site was written for one
  memory. Fixed: both grows count the defining instance's other objects. Test:
  `the_growth_ceiling_is_summed_over_an_instances_memories_and_tables`. wazmrt has the same check (C58).
- **A C ABI call that did nothing (4.1.0, found answering C56):** `wasmrt_wasi_config_inherit_stdin` set a flag no
  code read — a placeholder where behaviour belongs, invisible to every gate because nothing asserted its effect.
  Fixed: it grants the process's stdin (`WasiCtx::inherit_stdin`). Test: 🔁 since the 4.1.0 review (B1) the C ABI
  path has one, `wasi_config_inherit_stdin_gives_the_guest_the_process_stdin` (the test binary re-runs itself as a
  child with a piped stdin, since a test cannot feed its own); the CLI path, `cli_wasi_stdin.rs`.
- **A guest-sized GC array was allocated before any check (5.0.0, found building letter H47):** `array.new` /
  `array.new_default` built their element vector — length from the guest, 16 bytes a slot — before the object
  ceiling was consulted, so a length of 2^30 asked the host for 16 GiB. Lesson: a ceiling must be checked before
  the allocation it bounds, not by the code that stores the result. Fixed: `gc_admit` checks the notional bytes
  first. Test: `a_huge_array_is_refused_before_it_is_allocated` (not run inverted: it would allocate 16 GiB).
- **Half a rule family moved (5.0.0, review of W13, B1 / B2):** W13 moved the declared-supertype refusals to decode
  in wasm-tools' words, but left their neighbours in the same wasmparser pass — a type index past its rec group, and
  the descriptor clause rules — at validation. Same verdicts, but a later group's decode fault could be named before
  an earlier group's link fault, and `UndefinedType` / `InvalidDescriptor` had no offset. Lesson: when a check moves
  to match a reference implementation's order, move everything that reference checks in the same pass, and read its
  order in its source (wasmparser `canonical.rs`), not from probes. Fixed `b376948`; 11 rows in
  `subtype_refusals_in_wasm_tools_words_and_order`.
