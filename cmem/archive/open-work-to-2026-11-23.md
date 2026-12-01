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
