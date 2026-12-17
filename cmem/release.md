# release.md — every release, newest first

🔒 **One place for the release record in every project** (owner, 2026-11-10, decision D3: "releases
should be recorded in one place in every project; … release.md should be the file name with the
newest first in the 'Release History' with a summary of what changed in each one"; workspace letter
H33, release-process.md § 5 U11). How a release RUNS is `releasing.md` (the checklist, the tooling);
what each one WAS is here. Moved here on 2026-11-12 from `releasing.md` § Status, § 1.0.0, § 0.9.0
and § Previous, with every claim as it was written; `CHANGELOG.md` stays the public note per version.

**Each entry, from the next release on** (checked by `bun scripts/release-record.ts entry X.Y.Z`
in `gate.ts --release`, which `release.ts` runs locally BEFORE it pushes; 🔁 since 2026-11-19, H37):

- the heading `### X.Y.Z — YYYY-MM-DD — <one line>` (an em dash, en dash or hyphen; a real date);
- a summary of what changed (prose, at least one line);
- 🔒 one `Tested on: <OS and version> (<platform ID>)` line per platform the full suite ran on (the
  distro named for Linux), and — unless all six IDs are listed — `Other platforms: not yet tested.`
  (owner, 2026-11-19; `platforms.md`). The same lines open the CHANGELOG section, which the Release
  page is made from (`release-record.ts notes` checks them there too);
- "Platforms verified": one result line per platform — version, commit, date, platform ID, suite
  counts (`review-process.md` § 12 of the workspace standard);
- after CI: the run id, the tag's commit, the Release page's author, the three crates read back from
  crates.io, and what was checked as a user (U10: `cargo install wasmrt --version X.Y.Z` in a
  scratch folder, then `wasmrt --version`).

The review is no longer recorded here: its result is the `Review complete: <commit>` line of the
gitignored `review-issues.md`, read by `review-gate.ts` (H37 (d)). *(2026-11-12 to 11-19, H35: each
entry needed `**Security review:**` and `**Hardening review:**` lines ending "Ended by an empty round:
round N, date."; no release was made under that rule.)* Releases before 2026-11-12 record no reviews.

## Release History

### 5.1.2 — 2026-12-17 — host allocations a guest can drive are bounded or refused

A patch release (owner, 2026-12-17: "release", level patch when asked). Letter C66 addendum 2 (rsxtk on 5.1.1): H3, a
table, or a call frame's first capacity, the host cannot allocate is refused (`TableLimitExceeded` / -1, call stack
exhausted), not an abort; H4, file writes no longer gather every iovec. The review then bounded file reads and stdio
writes the same way (one 64 KiB buffer, large iovecs direct), made GC arrays and `random_get` fallible, and capped a
guest path at 128 KiB (`NAMETOOLONG`). Contract v53 (record-only): a table entry's 8 bytes are notional. The
`Linker` doc example runs, so no test is ignored.

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v5.1.1..7444f14`: B-F1, B-F2, H-F1, H-F2, then HR-F1 found by the hardening
  re-review (the path cap) and the surface gate on its new constant (made `pub(crate)`); re-review 2 EMPTY in all
  five. `Review complete: 8ea3086`; the doc example after it (`03af21f`) and these notes re-reviewed (below).
- **Platforms verified** (nightly `708c94ef0`, `8ea3086`, 2026-12-17):
  - `win-x64`: gate 25 / 25, workspace 694 / 0 / 1 ignored (the `Linker` doc example; 695 / 0 / 0 at `03af21f`),
    5.1.1's tests 99 / 0, C gate, binary-paths PASSED, Miri PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed),
    carry-forward vs v5.1.1 floor patch (S1 and S3).
  - `linux-x64`: the same, workspace 696 / 0 / 1, 5.1.1's tests 101 / 0.
- **Checklist:** floor PATCH by the API (surface unchanged) and by behaviour. Size (5.1.1 → 5.1.2): win-x64 CLI
  1,238,528 → 1,242,112 B (+0.3%), DLL 804,352 → 808,448 B (+0.5%); linux-x64 CLI 1,297,992 → 1,302,096 B (+0.3%),
  `.so` 851,848 → 855,824 B (+0.5%). Speed (win-x64, process CPU ms, median of 9 alternating, 5.1.1 → 5.1.2):
  `sum(1e8)` 1,656 → 1,609, `fib(30)` 156 → 141: level (a first wall-clock run showed `fib` 176 → 314 ms; the same
  v5.1.1 source rebuilt read 325, then every build read ~175: the host, not the code). Standalone: the CLI runs with
  `PATH` cut to the system folders; imports KERNEL32, ntdll, bcryptprimitives and `api-ms-win-*` only.
- **The run** (the notes `4170f98` re-reviewed to EMPTY, `Review complete: 4170f98`; the bump `5096869`, pushed by
  `release.ts` after `gate --release` 29 / 29): workflow run `50180948052`, success. Tag `v5.1.2` (annotated,
  `74a3182`, by `github-actions[bot]`) on `5096869`, read back; the Release page by `github-actions[bot]` from the
  CHANGELOG section (no assets); crates.io 5.1.2 for the three crates, none yanked.
- **As a user (U10):** `cargo +stable install wasmrt --version 5.1.2 --locked` into a scratch folder: `wasmrt --version`
  → `wasmrt 5.1.2 (abi 1)`; a WASI guest prints `hi`, exit 0. Released surface recorded (`392f1b9`).

### 5.1.1 — 2026-12-17 — the release script checks its package list

A patch release with no crate change (owner, 2026-12-17: "release", then "Release 5.1.1 anyway" when asked, since
nothing that ships had changed): `release.ts` compares `LOCK_PACKAGES` with `cargo metadata` (the 12-17 review's H1).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `4f7401a..6bf1543` (the bump, the released surface, memory): four empty,
  hardening H1 below the floor, fixed in `c5e706d` (owner: "fix the release.ts package list"); its re-review EMPTY.
  `Review complete: c5e706d`.
- **Platforms verified** (`c5e706d`, 2026-12-17):
  - `win-x64`: gate 24 / 24, workspace 685 / 0 / 1 ignored, 5.1.0's tests 99 / 0, C gate, binary-paths PASSED, Miri
    PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v5.1.0 floor patch (S1 and S3).
  - `linux-x64`: the same, workspace 687 / 0 / 1, 5.1.0's tests 101 / 0.
- **Checklist:** floor PATCH by the API and by behaviour. Size: unchanged from `v5.1.0` built the same way (win-x64
  CLI 1,238,528 B, DLL 804,352 B; linux-x64 CLI 1,297,992 B, `.so` 851,848 B: 5.1.0's entry has 851,832, measured
  at `509e4bb` before its bump; the tag rebuilt in the same target gives 851,848). Speed: no code change.
- **The run** (the notes `ebdc901` re-reviewed to EMPTY, `Review complete: ebdc901`; the bump `ef636ea`, pushed by
  `release.ts` after its new package-list check and `gate --release` 28 / 28): workflow run `50147788520`, success.
  Tag `v5.1.1` (annotated, `7d41e5c`, by `github-actions[bot]`) on `ef636ea`, read back; the Release page by
  `github-actions[bot]` from the CHANGELOG section (no assets); crates.io 5.1.1 for the three crates, none yanked.
- **As a user (U10):** `cargo +stable install wasmrt --version 5.1.1 --locked` into a scratch folder: `wasmrt --version`
  → `wasmrt 5.1.1 (abi 1)`; a WASI guest prints `hi`, exit 0. Released surface recorded (`6d2ca29`).

### 5.1.0 — 2026-12-17 — a faster interpreter, `--preload`, and output that cannot be written fails the run

A minor release (owner, 2026-12-17: "release"; floor MINOR: additions to the API). W16 items 1-5 (the interpreter
14-35% faster: opt-level 3, loads and stores in the hot dispatch, a branch that carries no values only cuts the stack,
superinstructions); C66 S1 (a directory fd re-pointed out of its preopen), H1 (allocation aborts) and H2 (frames
charged against `--max-memory`, contract v50); contract v47's output failures, v49's `proc_exit` status, finding (a)'s
`proc_exit` in a start function; `--preload NAME=PATH` (v51, letter C68); `Instance::from_store`; the writers,
`OutputWriter` and `errno::PIPE`; contract v52 (a stream closed before start on unix is described, not detected).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v5.0.3..6b71169`: B1 (the frame charge undocumented), B2 and H2-H4
  (`wasmrt-web`), H1 (`gate.ts` did not parse); re-review 1 found N1 (`wr_drop`), re-review 2 empty; full suite 1
  failed on linux (F1, `>&-` exited 0: Rust's start-up reopens a closed fd), decided by the owner as v52 after a safe
  `/proc` check failed healthy runs; re-reviews 3 and 4, then full suite 2 green. `Review complete: 509e4bb`.
- **Platforms verified** (nightly `708c94ef0`, `509e4bb`, 2026-12-17):
  - `win-x64`: gate 24 / 24, workspace 685 / 0 / 1 ignored, 5.0.3's tests 90 / 0, C gate, binary-paths PASSED, Miri
    PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v5.0.3 floor patch (S1 and S3).
  - `linux-x64`: the same, workspace 687 / 0 / 1 (the unix-only tests).
- **Checklist:** floor MINOR by the API (additions only) and PATCH by behaviour. Size (5.0.3 → 5.1.0): win-x64 CLI
  1,046,528 → 1,238,528 B (+18.3%), DLL 685,056 → 804,352 B (+17.4%); linux-x64 CLI 1,119,632 → 1,297,992 B (+15.9%),
  `.so` 740,592 → 851,832 B (+15.0%). Speed (win-x64, wall ms, median of 9 interleaved, 5.0.3 → 5.1.0): `sum(1e8)`
  2,578 → 1,856 (−28%), Rust `fib(30)` 132 → 111 (−16%).
- **The run** (the notes `5f438f2` re-reviewed to EMPTY; the first bump `b97e3e0` was refused by `release.ts`, whose
  Cargo.lock guard counted 3 packages, not 4 (R1): dropped unpushed, fixed in `4f7401a`, re-reviewed EMPTY,
  `Review complete: 4f7401a`; the bump `4a4a7f6`, pushed by `release.ts` after `gate --release` 28 / 28): workflow
  run `50137132348`, success (checks, tag, release, publish). Tag `v5.1.0` (annotated, `7859903`, by
  `github-actions[bot]`) on `4a4a7f6`, read back; the Release page by `github-actions[bot]` from the CHANGELOG
  section (no assets); crates.io 5.1.0 for `wasmrt-core`, `wasmrt-capi` and `wasmrt`, none yanked.
- **As a user (U10):** `cargo +stable install wasmrt --version 5.1.0 --locked` into a scratch folder: `wasmrt --version`
  → `wasmrt 5.1.0 (abi 1)`; a WASI guest prints `hi`, exit 0. Released surface recorded (`e6e8301`).

### 5.0.3 — 2026-12-04 — smaller builds: the 64-byte function alignment dropped

A patch release (owner, 2026-12-04: "Drop it", then "release"). `.cargo/config.toml` loses W9's
`-align-all-functions=6` on the three x86-64 host tables (`98082ff`): measured with and without on both hosts, level
on win-x64, level or faster on linux-x64. No code change; public API unchanged (surface current).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v5.0.2..a837887`: EMPTY in all five (one below-floor note, N1: the gate's
  RUSTFLAGS warning names only the path flag). `Review complete: a837887`.
- **Platforms verified** (nightly `708c94ef0`, `a837887`, 2026-12-04):
  - `win-x64`: gate 24 / 24, workspace 665 / 0 / 1 ignored, 5.0.2's tests 90 / 0, C gate, binary-paths PASSED, Miri
    PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v5.0.2 floor patch (S1) and over wasmtk's corpus
    (S3) floor patch.
  - `linux-x64`: the same, every count equal.
- **Checklist:** floor PATCH by the API (surface unchanged) and by behaviour (S1 / S3). Size (5.0.2 → 5.0.3, win-x64):
  CLI 1,084,928 → 1,046,528 B (−3.5%), DLL 713,216 → 685,056 B (−3.9%); linux-x64 CLI 1,161,424 → 1,119,632 B, `.so`
  772,272 → 740,592 B. Speed (process CPU ms, median of 9 interleaved, with → without): win-x64 sum 1,297 / 1,312,
  mem 1,766 / 1,750, fib 453 / 453, struct 453 / 469, array 594 / 578; linux-x64 sum 1,602 / 1,611, mem 2,384 / 2,093,
  fib 499 / 495, struct 576 / 538, array 668 / 650.
- **The run** (after the bump `be05819`, pushed by `release.ts` after `gate --release` 28 / 28; the notes `217efb6`
  re-reviewed to EMPTY first, `Review complete: 217efb6`): workflow run `47416258149`, success. Tag `v5.0.3` on
  `be05819`, read back; the Release page by `github-actions[bot]`; crates.io 5.0.3 for the three crates, none yanked.
- **As a user (U10):** `cargo +stable install wasmrt --version 5.0.3 --locked` into a scratch folder: `wasmrt --version`
  → `wasmrt 5.0.3 (abi 1)`; `sum(1000)` → 499500. Released surface recorded (`3fd1dcb`).

### 5.0.2 — 2026-12-04 — GC fields at their declared widths, faster interpretation, "unknown type" where wasm-tools reports it

A patch release (owner, 2026-12-04: "We will release these fixes in the patch 5.0.2", then "release"; during the
release "Optimize struct access first" and "Do W14 first, then release"). W15: GC fields and elements stored at their
declared widths (a reference as an 8-byte code; wide host addresses in an indexed table), so `max_gc_bytes` counts what
the fields hold; per-instance GC slots (`gc_load` / `gc_store`). W14 (option B): a hot first match ahead of the big one.
"unknown type N" at wasm-tools' offset and in its words. P1: no build-machine path in the binaries (std's paths kept as
`/rustc/<commit>`, gate step `binary-paths.ts`; a checkout builds with the pinned nightly). Definitions re-pinned to
binaryang `v4.2.0` (labels only). Public API unchanged (surface current).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v5.0.1..379398c`: B1 (a checkout needs the pinned nightly; docs), B2 (the
  huge-array test at 64 GiB again), H1 (wide hosts indexed, O(log n)) fixed in `8a3eb4f`, re-review EMPTY, full suite
  green. Release step 1a then found S1 (W15's helpers inlined into `run`: `sum` 4% slower), fixed by keeping them out
  of line; the owner chose the GC slots and W14 (`6f3d463`); its review (`8a3eb4f..6f3d463`) EMPTY in all five.
  `Review complete: 6f3d463`, fast-forwarded into `main`.
- **Platforms verified** (nightly `708c94ef0`, `6f3d463`, 2026-12-04):
  - `win-x64`: gate 24 / 24, workspace 665 / 0 / 1 ignored, 5.0.1's tests 90 / 0, C gate, binary-paths PASSED, Miri
    PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v5.0.1 floor patch (S1) and over wasmtk's corpus
    (S3) floor patch.
  - `linux-x64`: the same, every count equal.
- **Checklist:** floor PATCH by the API (surface unchanged) and by behaviour (S1 / S3). Size (5.0.1 built today from
  `git archive` in its own target dir): CLI 1,084,928 B (1,072,640, +1.1%), DLL 713,216 B (701,440, +1.7%) — W15's
  storage and index, W14's first match. Speed (process CPU time, median of 9 interleaved rounds, vs 5.0.1): `sum` 1,766
  → 1,375 ms (−22%), `mem` 2,516 → 1,891 (−25%), struct get/set 562 → 484 (−14%), array 719 → 609 (−15%), `fib`
  469 → 484 (min 453 → 438: level). Placement (function align 0 / 16 / 64): `sum` within 1–5% (5.0.1: 9–13%). Both
  binaries import only Windows-provided DLLs; the CLI runs from an empty folder on a system-only `PATH`.
- **The run** (after the bump `a7b402c`, pushed by `release.ts` after `gate --release` 28 / 28; the notes `3092102`
  re-reviewed to EMPTY first, `Review complete: 3092102`): workflow run `47388905330`, success. Tag `v5.0.2` on
  `a7b402c`, read back; the Release page by `github-actions[bot]` from the CHANGELOG section; crates.io 5.0.2 for
  `wasmrt-core`, `wasmrt-capi` and `wasmrt` (read back 2026-12-04).
- **As a user (U10):** `cargo +stable install wasmrt --version 5.0.2 --locked` (stable 1.100) into a scratch folder:
  `wasmrt --version` → `wasmrt 5.0.2 (abi 1)`; an `i8` array of 1,000,000 elements runs under `--max-gc-bytes 1000008`
  and traps "GC heap exhausted" under 1000007 (5.0.1 needed 16 MB). Released surface recorded (`ac900c1`).

### 5.0.1 — 2026-12-02 — the 5.0.0 review's notes: type indexes and hand-built modules held to the same limits

A patch release (owner, 2026-12-02: "release", level "Patch, 5.0.1" — chosen over the floor's MAJOR for one stricter
rule: a `Module` built in code or from `.wat` with more than 100 memories or a subtype chain deeper than 63 is now
refused by `validate`, as a decoded one was in 5.0.0). The below-floor notes of the 5.0.0 reviews (`b59dbfb`): a type
index past 2^20 − 1 refused where read in wasm-tools' words (wasmparser's `PackedIndex`); `check_decode_limits`; twelve
rustdoc links unlinked and `cargo doc -D warnings` in the gate (23 steps); the licence ledger names `canonical.rs` and the
C62 values, and each crate's copy matches it (`2801ab0`). Public API unchanged (surface current).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v5.0.0..85bc877`: EMPTY in all five. Full suite 1 failed on both platforms at the
  gate's licence-copies step (L1: the crate copies of `third_party/LICENSES.md` not updated with the root) — fixed
  `2801ab0`, re-review 1 EMPTY in all five, full suite 2 green. `Review complete: 2801ab0`, fast-forwarded into `main`.
- **Platforms verified** (nightly `708c94ef0`, `2801ab0`, 2026-12-02):
  - `win-x64`: gate 23 / 23, workspace 657 / 0 / 1 ignored, 5.0.0's tests 90 / 0, C gate, Miri PASSED, S2 64,603 / 0 / 0
    over 288 (0 regressed), carry-forward vs v5.0.0 floor patch (S1) and over wasmtk's corpus (S3) floor patch.
  - `linux-x64`: gate 23 / 23, workspace 657 / 0 / 1 ignored, 5.0.0's tests 90 / 0, C gate, Miri PASSED, S2
    64,603 / 0 / 0, carry-forward floor patch.
- **Checklist:** floor PATCH by the API (surface unchanged) and by behaviour (S1 / S3); the hand-built rule is the
  owner's patch. Size (5.0.0 built today from `git archive` in its own target dir): CLI 1,072,640 B (1,072,128, +512),
  DLL 701,440 B (699,904, +1,536) — the new checks. Speed (bench, A/B): cold 1.70–1.71 ms (1.74–1.77; one 2.28 outlier
  not repeated in three re-runs), steady 419–456 Mops/s (432–445): within the spread. Both binaries import only
  Windows-provided DLLs; the CLI runs from an empty folder on a system-only `PATH`.
- **The run** (after the bump `3b95e7b`, pushed by `release.ts` after `gate --release` 27 / 27; the notes `cf1a5a8`
  re-reviewed to EMPTY first, `Review complete: cf1a5a8`): workflow run `46990793690`, all four jobs success. Tag
  `v5.0.1` (annotated, `e2a34d7`) on `3b95e7b`, read back with `ls-remote`; the Release page by `github-actions[bot]`
  from the CHANGELOG section (no assets); crates.io 5.0.1 for `wasmrt-core`, `wasmrt-capi` and `wasmrt`, none yanked,
  each by trusted publishing from that run at `3b95e7b` (read back 2026-12-02).
- **As a user (U10):** `cargo install wasmrt --version 5.0.1 --locked` into a scratch folder: `wasmrt --version` →
  `wasmrt 5.0.1 (abi 1)`; a `.wat` with 101 memories refused "decode failed at offset 11: memories count exceeds limit
  of 100" (exit 1). Released surface recorded (`a7b9a18`).

### 5.0.0 — 2026-12-02 — one byte budget, a GC byte ceiling, wasmtime's limits, type refusals at decode

A major release (owner, 2026-12-02: "merge to main, then release"; the level MAJOR set by the API, recorded since
2026-12-01). Letter H47 steps 1–3: an instance's memories and tables share one byte budget (`--max-memory`, 8
bytes a table entry); a GC ceiling in bytes (`--max-gc-bytes`, `ResourceLimits::max_gc_bytes`, the C ABI's
`wasmrt_config_set_max_gc_bytes`), documented as bytes EVER made, since the runtime will have no collector. Letter
C62: more than 100 memories or a subtype chain deeper than 63 refused at decode, in wasmtime's words and offsets.
W13 and its review: a rec group's type rules (an index past the group, a final / non-matching / too-deep
supertype, the custom-descriptors links) refused at decode in wasm-tools 1.263's words, offset and order; two
wasm-tools rules not adopted, as the spec suite asserts the opposite. R1: the D1 check reads binaryang's spellings.
W9: 64-byte function alignment for builds from the repository. `DecodeError` gains `SubtypeTooDeep` and
`BadSubtype`; `ResourceLimits` gains `max_gc_bytes`.

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v4.1.0..c26cea0` (B1-B3, H1 fixed `cb41a89`; H2 recorded), the W12 review
  over `cb41a89..e08f269` (EMPTY), and the review over `e08f269..0bc199b` (basic B1, B2 — an index past the rec
  group, the descriptor clause rules — fixed `b376948`; hardening, licensing, security, privacy EMPTY; re-review 1
  EMPTY in all five). `Review complete: b376948`, merged to `main` (`42a2ba8`).
- **Platforms verified** (nightly `708c94ef0`, `0bc199b` + the B1 / B2 fixes, 2026-12-02; only memory notes and the
  release notes after):
  - `win-x64`: workspace 657 / 0 / 1 ignored, gate 21 / 22 (publish dry run: the uncommitted fixes), 4.1.0's tests
    89 / 0, C gate, Miri PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v4.1.0 0 / 0 (S1) and
    0 / 0 over 30,023 pairs of wasmtk's corpus (S3).
  - `linux-x64`: workspace 657 / 0 / 1 ignored, gate 21 / 22 (same), 4.1.0's tests 89 / 0, C gate, Miri PASSED, S2
    64,603 / 0 / 0, carry-forward 0 / 0.
- **Checklist:** floor MAJOR by the API (a public field, two enum variants), PATCH by behaviour (0 / 0). Size: CLI
  1,071,616 B (4.1.0 built today the same way: 1,031,168, +3.9%), DLL 699,904 B (669,696, +4.5%) — the alignment
  (W9; the CHANGELOG says so). Speed (bench, three A/B rounds): cold start 2.09–2.27 ms (2.12–2.27), steady 343–366
  Mops/s (335–351). Both binaries import only Windows-provided DLLs; the CLI runs from an empty folder on a
  system-only `PATH`.
- **The run** (after the bump `85b94a8`, pushed by `release.ts` after `gate --release` 26 / 26; the notes re-reviewed
  to EMPTY first, `Review complete: b8360ab`): workflow run `46972345135`, all four jobs success. Tag `v5.0.0`
  (annotated, `bb72c26`, by `github-actions[bot]`) on `85b94a8`, read back with `ls-remote`; the Release page by
  `github-actions[bot]` from the CHANGELOG section (no assets); crates.io 5.0.0 for `wasmrt-core`, `wasmrt-capi` and
  `wasmrt`, none yanked, each by trusted publishing from that run at `85b94a8` (read back 2026-12-02).
- **As a user (U10):** `cargo install wasmrt --version 5.0.0 --locked` into a scratch folder: `wasmrt --version` →
  `wasmrt 5.0.0 (abi 1)`; a final supertype refused "decode failed at offset 13: sub type cannot have a final super
  type"; `--help` names `--max-gc-bytes` as bytes EVER made. Released surface recorded (`611b6d6`).

### 4.1.0 — 2026-11-30 — a WASI guest reads its stdin; growth ceilings summed per instance

A minor release (owner, 2026-11-30: "release", level "Minor: 4.1.0 now", with wazmrt's answer to C58 still open, as
C50 was at 3.0.0). From rsxtk's port to `wasmrt-core`: a WASI guest reads the process's stdin on demand
(`WasiCtx::inherit_stdin`, on in `wasmrt wasi`; the C ABI's `wasmrt_wasi_config_inherit_stdin`, a stub until now,
works) — letter C56; `memory.grow` / `table.grow` count all of the defining instance's memories / tables against the
ceiling, as instantiation does — letter C57 (wazmrt still checks one object: C58). One function added; nothing
removed or changed.

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v4.0.0..4254d2e`, each reviewer first rebuilding the C ABI: basic B1 (the
  C ABI's `inherit_stdin` had no test) fixed `ded1f7c`, B2 (wazmrt disagrees: unsummed ceilings, several iovecs per
  stdin read) recorded in `divergences.md` and C58; hardening, licensing, security, privacy EMPTY. Re-review 1 EMPTY
  in all five classes. `Review complete: aea3723`, merged to `main`.
- **Platforms verified** (nightly `708c94ef0`, `4254d2e` + the B1 test, 2026-11-30; only memory notes after):
  - `win-x64`: workspace 647 / 0 / 1 ignored, gate 21 / 22 (publish dry run: the uncommitted test), 4.0.0's tests
    86 / 0, C gate, Miri PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v4.0.0 0 / 0 (S1) and
    0 / 0 over 30,023 pairs of wasmtk's corpus (S3).
  - `linux-x64`: workspace 647 / 0 / 1 ignored, gate 21 / 22 (same), 4.0.0's tests 86 / 0, C gate, Miri PASSED, S2
    64,603 / 0 / 0, carry-forward 0 / 0.
- **Checklist:** floor MINOR (an addition) by the API, PATCH by behaviour (0 / 0). Size: CLI 1,031,168 B (4.0.0
  built today the same way: 1,025,536, +0.5%), DLL 669,696 B (661,504, +1.2%). Speed (bench, three A/B rounds): cold
  start 2.10–2.16 ms (2.14–2.18), steady 397–431 Mops/s (390–407), toy cold start within noise. Both binaries import
  only Windows-provided DLLs; the CLI runs from an empty folder on a system-only `PATH`.
- **The run** (after the bump `0b00087`, pushed by `release.ts` after `gate --release` 26 / 26; the notes re-reviewed
  to EMPTY first, `Review complete: 152c315`): workflow run `46505977068`, all four jobs success. Tag `v4.1.0`
  (annotated, `3146660`, by `github-actions[bot]`) on `0b00087`, read back with `ls-remote`; the Release page by
  `github-actions[bot]` from the CHANGELOG section (no assets); crates.io 4.1.0 for `wasmrt-core`, `wasmrt-capi` and
  `wasmrt`, none yanked, each by trusted publishing from that run at `0b00087` (read back 2026-11-30).
- **As a user (U10):** `cargo install wasmrt --version 4.1.0 --locked` into a scratch folder: `wasmrt --version` →
  `wasmrt 4.1.0 (abi 1)`; `echo hi from stdin | wasmrt wasi echo.wat` → `hi from stdin`. Released surface recorded
  (`95cf594`).

*Releases 4.0.0 and 3.0.0: [archive/release-3.0.0-4.0.0.md](archive/release-3.0.0-4.0.0.md).
Release 2.0.2: [archive/release-2.0.2.md](archive/release-2.0.2.md). Releases 2.0.1 back to 0.1.0: [archive/release-to-2.0.1.md](archive/release-to-2.0.1.md).*
