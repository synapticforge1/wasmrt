# open-work.md up to 2026-11-23 — archived verbatim

The live file was cut to open items only on 2026-11-23 (owner: "move the history to the archive and only keep
the actual open items"). Below: the file as it stood, unchanged.

---

# open-work.md — what is outstanding, and the current state

**The ONE list of open work, and the only place the status line lives** (workspace
`memory-conventions.md`). Each item points at its record. Completed work leaves this file; its record
stays in the topic file named.

## 🚦 State — measured 2026-11-12

* Spec suite **64,603 / 0 / 0 over 288 files** (`bun scripts/behaviour-s2.ts`: 0 regressed,
  2026-11-09; not re-run 2026-11-12 — no `src/` change since).
* **`bun scripts/gate.ts` 16 / 16 green after review round 2's fixes** (2026-11-12, a fresh clone,
  rustc `708c94ef0`; **608** tests, 0 failed, 1 ignored; self-tests 53 / 50 / 45 / 18 —
  `check-versions.ts` new; `known-issues.md` R1–R26). CI on Linux green for round 1's fixes (run
  43292464301). *Round 1: 15 / 15; before it: 12 / 12*
  **606 workspace tests**, 0 failed, 1 ignored; clippy `-D warnings`; `surface.ts --check`, eol,
  definitions, the C-ABI gate (`CC=gcc` on this host); the release-script self-tests 34 / 36 / 22;
  v2.0.0's integration tests against HEAD 70 / 0; the publish dry run. The same list is CI's
  `checks` (`testing.md`, top).
* **2.0.2 RELEASED 2026-11-20 (UTC)**: tag `v2.0.2` (CI's) = release commit `b3fb838`; run
  44643955150 green in all four jobs; all three crates at 2.0.2 on crates.io, the licence files in
  each; `cargo install` as a user → `wasmrt 2.0.2 (abi 1)`; `surface/released.txt` from the tag
  (`9cd567c`, surface identical). The bump floor since: **PATCH**. Detail: [release.md](release.md)
  § 2.0.2. Open next: I9 (`prev-tag-tests.ts` cleanup), I1–I8 (`review-issues.md`).
* **2.0.1 RELEASED 2026-11-09 (no code changes since 2.0.0)**: tag `v2.0.1` = release commit `c3cb7dd`;
  all three crates at 2.0.1 on crates.io (verified through its API); Release page by
  `github-actions[bot]` through the REST API (H30, run 42724412211). `surface/released.txt` records it
  (surface identical to 2.0.0's). The bump floor since: **PATCH**. Detail: [release.md](release.md) § 2.0.1.
  *(2.0.0: tag `v2.0.0` = `1715139`; 1.0.0: tag `v1.0.0` = `9871fd4`.)*
* ⚠️ **The toolchain floats** (`rust-toolchain.toml` = `nightly`), so the binary sizes move with
  nothing changed in the source. **Proven 2026-11-09** by building the same tree in the same target
  directory on both nightlies: `19833af72` (2026-10-20) gives 2.0.0's CLI 846,848 B and DLL
  534,528 B exactly; `708c94ef0` (2026-11-03) gives 845,824 B and 535,552 B. Speed over six
  alternating rounds: the new nightly is about 2–4% slower at the median, with the ranges overlapping.
  Both run about 15% slower than on 2026-10-24 (machine state). Whether to pin a dated nightly is a
  question for T11, which decides the contest on size and speed.
* **binaryang pinned at v2.2.0** (`6e1923397def`; D2 2.2.0 with `typeRules` / `encodingRules`).
  **wasmrt = binaryang 2.2.0 on all 6,860 judgements** (wazmrt's `d2-matrix.ts`: wasmrt's S1 corpus
  × D2's 49 configurations), and `definitions_check` holds both rule lists in `cargo test`.
* Contract mirror **v41** (2026-10-27, ledger C7), byte-identical to wazmrt's committed copy
  (`0edbc5c`, SHA-256 `e951b402…`). v41 is record-only: a `(@custom "name" …)` is the only `name`
  section on both runtimes. **Verified by running both** on 2026-10-27 (wazmrt 5.0.0 built from a
  `git archive` of `0edbc5c`, wasmrt `2ee6628` release, wasm-tools 1.262): wazmrt's two `h8-fixtures`
  and a `"names"` control (kept, plus a generated `name`) assemble to the same bytes on all three.
  Before it: the type rule AGREED (v39), the table-initializer correction (v40). **Verified by running both** (wazmrt built
  from a `git archive` of `bd97ae2`, since its working tree was mid-edit): wazmrt ⇄ wasmrt **0 of
  2,401** over wazmrt's corpus and **0 of 6,860** over wasmrt's; wazmrt ⇄ binaryang 2.2.0 0 of 6,860
  over wasmrt's. Release lockstep ended at v33.
* History was rewritten twice (2026-10-23 paths, 2026-10-24 drive letters). An old commit id is looked
  up in `archive/history-map-2026-10-23.md`, then `archive/history-map-2026-10-24.md`.
* Workspace letters closed on wasmrt's side: H1, H2, H6, H8, H10 (steps 1 and 2), H13, H15, H16, H18, H19,
  H20, H21, H22, H23 (carry-forward), H24 (the rule 5.2 re-copy, cited as "H23" until the workspace
  renumbered it). H25: nothing addressed to wasmrt. **Answered 2026-10-27** (the workspace verifies
  and closes): H27 + C8 (★ block re-copied under the canonical stamp, 28 = 28, 0 differences; X18
  prose in `docs/port/06-build-docs-licensing.md`), H28 (recorded in `design-decisions.md` PRIVACY;
  wasmrt keeps no `cmem/` contact note), C7 (v41 mirrored), the binary path scan (`git grep -a`:
  clean), and the pull line (`CLAUDE.md` and this INDEX now read `workspace-correspondence.md` first).
* **Answered 2026-11-12** (the workspace verifies and closes): **H33**, the release flow in the
  owner's order — `release.yml` runs on `main`: `checks` (`gate.ts`) → CI's tag → the page → crates.io
  by trusted publishing, three crates in order, skip-if-listed, read back fatal; `bump.ts` makes the
  bump commit and runs the previous release's tests (U2, U3); `release.ts` pushes `main` only (U4);
  no `uses:`, Rust `nightly-2026-11-04` and Bun pinned and checked (U9); every release recorded in
  [release.md](release.md) (U11). Rehearsed end to end in a scratch clone (`releasing.md` § Tooling).
  **H34**: the owner-commands block (the workspace's write) committed as written. **H35**: the three
  review words beside it, wasmrt's slots in [review-process.md](review-process.md), and "release"
  refusing an entry without both reviews (`release-record.ts`, in `release.ts` and CI).
* **Answered 2026-11-09** (the workspace verifies and closes): **H30**, the release page now made
  through the REST API (`scripts/github-release.ts`, self-test 17/17, six mutants caught;
  `releasing.md` § Tooling). Measured by 2.0.1: the page's `author.login` = `github-actions[bot]`.
  **H31** and **H32** recorded (`design-decisions.md` § Tooling amendments 2026-11-08 / 11-09);
  nothing to move for H31 (1.4.4 already). **C8** (wasmrt is its creator): closed in the ledger.

## Open, in the order they unblock each other

**🔁 2.0.2 RESTARTED under the H37 review standard (owner, 2026-11-19: "option B").** The H35 rounds
1–3 (2026-11-12; `known-issues.md` R1–R26; round 3's fixes are `b0a29b9`) stop; 2.0.2 is reviewed
from the start under the five-class standard. Nothing was tagged or published; Cargo.toml says 2.0.1;
`origin/main` = `b0a29b9`. Round 3's unfinished items and the open ledger entries are now I1–I8 in
the gitignored `review-issues.md`. On the local branch `review-2.0.2`, uncommitted:
- **H37 adoption (a)–(g):** `review-process.md` rewritten; `review-issues.md` gitignored, the new
  `privacy-gate.ts` refuses it tracked; open issues moved; `review-gate.ts` replaces H35's record
  check (`release-record.ts reviews` → `entry`, with Tested on lines); `release.yml` `checks` no
  longer installs or runs anything; the seven review words in INDEX; `platforms.md` and every
  platform-specific setting tagged with its ID. New self-tests 33 / 25 / 40, each inverted by mutants.
  Plus H42's pointers (`../workspace/cmem/`).
- **Gate on the uncommitted adoption tree, 2026-11-19 (Windows, `win-x64`):** 18 of 19 steps green
  (cargo test all green, v2.0.1's tests 70 / 0, self-tests 33 / 25 / 55 / 50 / 40 / 23, C ABI,
  surface, both clippys); step 19, the publish dry run, refused the DIRTY tree by design — with
  `--allow-dirty` it packages all three crates (exit 0). Re-run on the committed tree.
- **Next:** the owner's "commit"; the gate again on the clean tree; then the first review — basic, hardening,
  licensing, security, privacy, one agent each, over `v2.0.1..` (gate scripts and review records
  excluded, § 10) — triage, fixes per class, re-review until empty; the full suite per platform
  that has a machine (`win-x64`; `linux-x64` under WSL if run); then the `### 2.0.2` entry and
  CHANGELOG section with their Tested on lines, `bump.ts patch`, `release.ts`.
- ✅ **The changed `release.yml` landed and ran** (2026-11-19, owner: "push"): `main` = `80891c6`,
  run 44642273945 — `checks` green, `tag` / `release` / `publish` skipped (version 2.0.1, `none`).
  Those three jobs are unchanged since 2026-11-12 and are first exercised by 2.0.2's release.
  Review complete at `f945956` (gitignored `review-issues.md`). 🔁 Owner's "release" (2026-11-19):
  notes and `release.md` entry committed, then `bump.ts patch` and `release.ts` — see `release.md`
  § 2.0.2 for the run.

0. ✅ **The crates.io trusted publishers are set** (owner, 2026-11-12: "trusted publisher is already
   set"; not readable from here without a crates.io login — the next release's `publish` job is the
   first real OIDC exchange, and if it fails there: fix the setting, "Re-run failed jobs", no new
   version). 🗓️ OWNER: the workstation's `cargo login` token can be revoked. **The first push of this
   change measures CI's `checks` on Linux** (state `none`: no tag, no publish) — read its run before
   any release relies on it.
1. **The review ladder** — T9 hardening, T10 bug hunt, T11 optimization, T12 security, in that
   order. 🔒 **Their version numbers come from the gate, not the plan** (owner, 2026-10-24, accepting
   `2.0.0` for the `exact`-type correction): each release after `2.0.0` is whatever `bump.ts` says. *(The ladder had pre-assigned `1.0.1`–`1.0.4`.)* T11 decides the contest: the CLI's 3.4 ms on
   the 48 KB module, in-process cold start, the unattributed ~5% loop regression, **the CLI's +31%
   since 0.9.0 (≈33 KiB of it attributed)**, the interpreter ladder, rsxtk on wasmtime vs wasmrt, the
   cdylib size gap, and the rlib (what rsxtk links) never measured. Record: `archive/roadmap-to-2.0.2.md` (T9–T12),
   `vision.md`, `bench/README.md`, `CHANGELOG.md` [1.0.0] "Size and speed".

## To relay — wasmrt cannot write there

* **wazmrt: nothing open.** *(Closed 2026-10-24, all measured on wazmrt `bd97ae2`: the
  table-initializer gap (v40; 0 of 6,860 over wasmrt's corpus); a constant expression with 9
  operands is accepted and element flags 8 refused (`b919ef2`), as by wasm-tools 1.262 and wasmrt;
  the type rule (v39); `call_ref` with GC on and function-references off (v37); §5 #13 (v36);
  `--features` (v38).)* For the record: wasmrt 1.0.0 accepted an `exact` reference with
  reference-types off, fixed on `main` (`known-issues.md`, top); wazmrt already refused it.
* **binaryang (its § 44 asks for every difference back):** re-pinned to v2.2.0; **wasmrt vs
  binaryang 2.2.0: 0 of 6,860 differ** after one wasmrt fix (an `exact` reference skipped
  reference-types; binaryang was right); wazmrt at `bd97ae2` 0 of 6,860 too. Remaining naming KNOWNs: `select.t` (0x1c) and the `null` forms of
  `ref.test` / `ref.cast` / `ref.cast_desc_eq`.
* **wasmtk:** its generated (gitignored) `tests/wasi/wasm_wasi_bundle/**/*.wat` include about ten
  modules that `throw 0` with no tag declared (`dynrt_eval_bundle/main_*.wat`,
  `sharedheap_bundle/main_wasic.wat`): wasm-tools refuses the source, and so does wasmrt. A
  generator defect, found by `scripts/wat-corpus.ts` on 2026-10-24 (the files appear and disappear
  between runs, so their builds are live).
* **The workspace (relayed 2026-10-26, owner-directed, as "Notes from wasmrt" in its
  `handoffs.md`):** its wasmrt letter rows, drift rows R1–R9 and `open-work.md` lines (539/603,
  "mirror v11–v31", lockstep, the compatibility gate) are behind; each comes with a check. Waiting
  on the workspace to verify. *(The ★ 6.1 pre-purge id: fixed canonically (C8) and re-copied here
  2026-10-27.)*
* **wazmrt (an observation, not a contract row):** building `0edbc5c` with `-Doptimize=ReleaseSmall`
  from a scratch `git archive` on 2026-10-27 failed wazmrt's own size gate: `wazmrt.lib` 1,075,426 vs
  ceiling 1,075,310 (+116); the `.exe` and `.dll` exactly at their ceilings. Cause UNMEASURED (a guess
  to check: a static library records object paths, and the scratch path was long). Relay through
  the owner.
* **GitHub:** old commit ids from both rewrites stay retrievable until its garbage collection; a full
  purge is a Support request (owner).

## Closed after 2026-11-23

* **W4 — the workstation's `cargo login` token: REVOKED** (owner, 2026-11-24: "I revoke the token in github and
  crates.io"). CI publishes by trusted publishing (first used for 2.0.2). The local `credentials.toml` copy of the
  revoked token remains until `cargo logout` removes it (the owner's call).

* **W2 — the review stages T9–T12: PERFORMED and CLOSED** (owner, 2026-11-24: "perform the W2 stage now and close
  it"). They are the workspace review's classes (review-process.md §1): T11 → the efficiency review, run first (calls
  3.1× faster, cold start 3.1–3.3 → 2.35 ms, a 7.3 MB body 1,861 → 828 MB; T11's open list answered in
  review-issues.md), T10 → basic, T9 → hardening, T12 → security — then licensing and privacy, two re-review rounds,
  and the full suite on win-x64 and linux-x64. Open from it: the opt-level speed / size decision (F2) and the efficiency
  items not done (FuncBody / FuncType clones, lazy element values, a smaller Instr, lazy per-function decode).
  The entry as it stood:
  > - **W2 — the review stages T9–T12** (T9 hardening, T10 bug hunt, T11 optimization, T12 security) predate
  >   the five-class review. 🔒 **Not published** (owner, 2026-11-23: "we will not publish the review ladder in
  >   the public space"): their rows left `ROADMAP.md` that day; they are tracked here only. 🗓️ The owner decides
  >   whether they become those reviews or stay separate stages. Their version numbers come from the gate.
  >   T11 holds the contest's open measurements: the CLI's 3.4 ms on the 48 KB module, in-process cold start,
  >   the unattributed ~5% loop regression, the CLI's +31% since 0.9.0 (≈33 KiB attributed), the interpreter
  >   ladder, rsxtk on wasmtime vs wasmrt, the cdylib size gap, the rlib never measured, and whether to pin a
  >   dated nightly locally (the floating `nightly` moves the sizes with no source change). Records:
  >   [vision.md](vision.md), `bench/README.md`, `CHANGELOG.md` [1.0.0] "Size and speed".

## Closed after 2026-11-23

- **W1 — the 3.0.0 release review**, then the release (owner's word). Committed and pushed since 2.0.2
  (`e54754c`): I11 (wasmtime's implementation limits, 🔒 owner 2026-11-24: "accept the measured limits that keep
  the program as robust as needed and as small as possible"), I12–I14 (decode refusals in wasmtime's words and
  offsets), the efficiency review (calls 3.1×, a large module's memory a third to two thirds lower), the CLI's safe writes and `pin`'s OS lock,
  the gnu toolchains and MSRV 1.100, the one-pass load (wasmtime's structural difference, closed), validation
  refusals in wasmtime's words, the C ABI store guard. 2026-11-25: the release review over the whole range is
  COMPLETE (R1, L1 and notes fixed, re-reviewed to empty, full suite on both platforms), the notes merged; open
  until CI has published and the release is read back as a user (`release.md`).
  ✅ CLOSED 2026-11-25: 3.0.0 released (CI run 45681894710; crates.io 3.0.0 ×3; read back as a user) — release.md.
- **W3 — split `interop.md`** (187 KB, the one file over the memory guide's limits). Co-owned with wazmrt
  (owner, 2026-11-20), byte-identical in both: one split, agreed through "Coordinate", made in both copies.
  ✅ CLOSED 2026-11-25 on wasmrt's side (owner: "perform the work on W3. wazmrt will follow suit"): split into 12 files, each section verbatim (rebuilt byte-identical by script), each under 25 KB; the mirror is R6.
- **W6 — a C callback can call a linker function on a linker the outer code holds `&mut`** (2026-11-25 review
  note, unproved): live only across `resolve` in `wasmrt_linker_instantiate` (a start function's callback). Same
  shape as the store hole; a `RefCell` on the linker would close it the same way.
  ✅ CLOSED 2026-11-25 (owner: "fix item W6"): not a hole. The linker is borrowed only for `resolve`, which runs no guest code; the start function runs after the borrow ends, and the instance owns its linked copies (Rc). PROVED by `a_start_function_callback_may_use_the_linker_being_instantiated_from` under Miri (a start-function callback defines into, redefines in and deletes that linker). Guarded: the borrow is confined to a block in `wasmrt_linker_instantiate`, with the reason; the header says a callback may use a linker.
- (W1's decided note, moved here with W1:)
  🔒 The five `--features` changes are DECIDED (owner, 2026-11-24: "I agree with the recommendations"): the three
  verdict changes are approved as implemented (multi-memory off: `memory.size`/`memory.grow` need `0x00`, a memarg's
  `0x40` flag is refused; reference-types off: an overlong `return_call_indirect` index is accepted); the `wasm3`
  preset keeps following binaryang (no threads, contract v32's rule); `atomic.fence` with a nonzero byte stays
  refused until shared-everything-threads is in scope.
- **W5 — the owner's calls (2026-11-25: "fix items 1")**: F2 opt-level "s" (`e4ca7db`); offsets and words
  (`a0e24ed`); efficiency items 5 and 6 (`a7e7d48`, `no_std` fix `c0771fd`); item 7, a 32-byte `Instr` (`6373cb9`,
  surface `c8b70ee`); item 9, lazy per-function decode — kept 2026-11-25 for more testing, tested further and then
  built 2026-11-30 (owner: "Engine: build it"): `b07224e`, surface `f64be91`. Peak memory 6-55% lower,
  compute-bound runs 2-6% slower (`review-issues.md` W5, "ITEM 9 BUILT"; CHANGELOG [Unreleased]).
  ✅ CLOSED 2026-11-30 (owner: "commit"). The next release is MAJOR (4.0.0).
- **W7 — the CLI built for wasip1 could not write a file** (found 2026-11-30 measuring item 9; owner: "research a
  fix for the std::process::id issue", then "yes apply the fix"): `process::id` panics on WASI, every WASI file
  looked read-only, `set_permissions` is ENOSYS. ✅ CLOSED 2026-11-30: `635ac3e` (verified under wasmrt and
  wasmtime; `review-issues.md` W5, "W7"). Not checked: `pin` on WASI (`File::try_lock`).
- **W8 — before 4.0.0**: the five-class review over `v3.0.0..c64459a` (B1, B2 fixed; re-review EMPTY; full suite on
  win-x64 and linux-x64), merged to `main` at `1dad514`; the notes re-reviewed EMPTY (`Review complete: 8b1d7cb`).
  ✅ CLOSED 2026-11-30: 4.0.0 released (owner: "release", "Major: 4.0.0"; CI run 46458609956; crates.io 4.0.0 ×3;
  read back as a user) — release.md.
- **W10 — rsxtk's letters C56 and C57**: C57, `memory.grow` / `table.grow` summed over the defining instance's
  memories / tables; C56, `WasiCtx::inherit_stdin` (live stdin, on in `wasmrt wasi`; the C ABI's call no longer a
  stub). `519d947`, surface `2fefdb4`; the 4.1.0 review (B1 a C ABI test `ded1f7c`, B2 relayed in C58) complete,
  merged at `aea3723`. ✅ CLOSED 2026-11-30: 4.1.0 released (owner: "release", "Minor: 4.1.0 now"; CI run
  46505977068; crates.io 4.1.0 ×3; read back as a user) — release.md.
- **R6 — wazmrt: mirror the `interop.md` split (letter C51).** ✅ CLOSED 2026-12-01 by wasmrt (creator): wazmrt's
  `4be6fc5` holds the 12 files blob-for-blob equal to wasmrt's `96d717b`; both copies then moved to contract v42.
- **R7 — wazmrt: the growth ceilings, summed (letter C58).** ✅ CLOSED 2026-12-01 by wasmrt (creator): wazmrt's
  `addfd2f` (on its `origin/main`, unreleased) sums per defining instance; `two_wasi.wat` run on both: exits 0 / 11 /
  1 / 10 identical. Contract v42 (wazmrt's rows) mirrored into wasmrt, 12 files `cmp`-equal. wasmrt confirmed: no
  host-made memory or table exists (every slot has a definer).
- **R5 — wazmrt: three `--features` verdicts (letter C50).** ✅ CLOSED 2026-12-01 by wasmrt (creator): wazmrt matches
  items 1–2 and adopted item 3 (contract v44–v45, on its `origin/main` `a0dec9b`, unreleased). Run on both (wazmrt
  built from `a0dec9b`): `atomic.fence` reserved byte `00` decodes, `01` is refused at decode; one imported table +
  99,999 defined accepted, + 100,000 refused in the same words — wasmrt counts the whole index space, imports
  included (§3.7b asked). v44–v45 mirrored, 12 files sha256-equal.
- **R8 — H47: one byte budget, the GC ceiling in bytes (letter C61).** ✅ wasmrt's part DONE 2026-12-01: wazmrt
  agreed the 256 MiB default and wrote contract v43; both built (wasmrt W11, wazmrt `bf0b28e`). Run on both: under
  `--max-memory 128K` `table.grow 8191` succeeds and `8192` fails; a 2,000-element i8 array refused under
  `--max-gc-bytes 1K`, run under `4K`; the flag after a guest word rc 1. C61 closed by wasmrt (creator); H47 is the
  workspace's to close.

## Shipped in 5.0.0 (2026-12-02), moved here from open-work.md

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
  at once" written in the Rust doc, `wasmrt.h`, `--help`, README, CHANGELOG (`0bc199b`, reviewed: `Review
  complete: b376948`), (c) no collector. Answered on H47; the workspace closes it once both have released.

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

- **R1 — binaryang** ✅ DONE 2026-12-02, `5446c21`: wasmrt and binaryang 2.2.0 agree on all 6,860 judgements; naming differences remain
  in D1: `select.t` (0x1c) and the `null` forms of `ref.test` / `ref.cast` / `ref.cast_desc_eq`.
  ✅ Relayed as workspace letter **C52** (owner, 2026-11-25; workspace `1c281d5`): does D1 intend its four spellings,
  and is the encoding D1's unique key? ✅ binaryang answered 2026-11-27: yes, all four are intended; yes, the
  encoding is the key; counting the four as a MATCH on D1's spelling is right (the key rule lands in D1 data 1.0.2).
  ✅ DONE 2026-12-02 (owner: "close R1/C52 if completed", then "before" 5.0.0): the D1 check compares on D1's
  spelling (`definitions_check.rs` `d1_label`: 0x1c is `select`, a nullable test / cast is `<op> null`), the four
  KNOWN entries removed. Gate test passes; four mutants each fail it (no select arm, no nullable guard, the null arm
  missing `ref.cast_desc_eq`, an old KNOWN entry put back: stale). C52 closed. In 5.0.0, after its review.

## Closed 2026-12-04 (owner: "yes" — close R2; R3 re-measured or closed)

- ✅ RESOLVED UPSTREAM 2026-12-04 — **R2 — wasmtk:** about ten generated `tests/wasi/wasm_wasi_bundle/**/*.wat` modules `throw 0` with no tag
  declared (`dynrt_eval_bundle/main_*.wat`, `sharedheap_bundle/main_wasic.wat`): a generator defect that
  wasm-tools and wasmrt both refuse (found by `scripts/wat-corpus.ts`, 2026-10-24).
- ✅ RESOLVED UPSTREAM 2026-12-04 — **R3 — wazmrt (an observation, not a contract row):** `0edbc5c` built `-Doptimize=ReleaseSmall` from a
  scratch `git archive` (2026-10-27) failed wazmrt's size gate: `wazmrt.lib` 1,075,426 vs ceiling 1,075,310
  (+116). Cause unmeasured (a guess: a static library records object paths). Relay through the owner.
- R2: wasmtk fixed the generator itself (its ld114, `aa211ec0`, 2026-10-24: a library's `throw 0` named the
  program's tag); the one file still refused, `dynrt_eval_bundle/main_wasic.main.wat`, is a gitignored output dated
  2026-10-24, untracked — stale, replaced by wasmtk's next bundle build. No letter was needed.
- R3: wazmrt found the cause itself (its `cmem/testing.md`, 2026-12-02): the static lib's size moves with the build
  path (+22 to +28 between clones); owner: "leave it to the CI" — the lib is graded in CI only. Not re-measured.

## Shipped in 5.0.2 (2026-12-04), moved here from open-work.md

As they stood at the release (tag `v5.0.2` on `a7b402c`); the two "Left" items stay open there (Align, C63).

- **W15 — GC objects stored at their declared widths: BUILT 2026-12-04, ships in 5.0.2** (owner: "approved",
  design § 11): `HeapObject` holds its fields' bytes (`data: Box<[u8]>`, 24 B a record); a reference is 8 bytes
  (null all ones; `any`/`extern` told apart by the top two bits, extern internalized; a host address past 2^62 in
  `Pools::wide_hosts`); func/exn verbatim. Docs finalized (Rust doc, `wasmrt.h`, README, `--help`, CHANGELOG,
  security-model.md). Left: the descriptor slot's charge, asked of wazmrt in letter C63; this entry moves to the
  archive when 5.0.2 is released.

- **W14 — a dispatch whose hot targets do not depend on placement: BUILT 2026-12-04, ships in 5.0.2** (owner: "Do W14
  first, then release"): [design-w14-dispatch.md](design-w14-dispatch.md) option B. Left: whether to drop the 64-byte
  function alignment (W9's flag), which W14 makes unnecessary for speed (−37 KB CLI) — the owner's call; Linux
  numbers not measured. Moves to the archive when 5.0.2 is released.

## Shipped in 5.0.3 (2026-12-04), moved here from open-work.md

- **Align — drop the 64-byte function alignment: DONE 2026-12-04, released in 5.0.3** (owner: "Drop it"): flag removed
  from the three x86-64 tables of `.cargo/config.toml`; measured level on win-x64, level or faster on linux-x64; CLI
  −38 KB. Ships in the next release; moves to the archive then.
