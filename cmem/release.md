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

### 4.0.0 — 2026-11-30 — functions decoded on first call, a 32-byte instruction, faster and leaner

A major release (owner, 2026-11-30: "release", level "Major: 4.0.0"). W5's efficiency items: a decoded
instruction is 32 bytes (was 64) with its large immediates boxed; each function is decoded on its first call
(`Code::body` + `Code::decode_ir()` replace `Code::ir`), so a large module that runs a small part of itself needs
far less memory (wasmrt's own CLI built for wasip1, `--version`: 20.6–20.9 → 9.2–9.3 MiB); function types looked
up once (validation was quadratic in imports × calls); element segments hold no copies; `opt-level = "s"`. Every
module-level refusal at wasmtime's offset, nearly all in its words. The CLI built for WASI writes files (W7). The C
ABI's linker may be used from a host callback (documented, proved under Miri). Breaking: the Rust API only (README
Breaking Changes, two rows).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the five-class review over `v3.0.0..c64459a` (owner: "review", 2026-11-30), each reviewer first
  rebuilding the C ABI (the owner's new first check, review-process.md §1a): basic B1 (a CHANGELOG claim) and B2
  (the licence ledger's binaryang version), both documents; hardening, licensing, security, privacy EMPTY. Fixed;
  re-review 1 EMPTY in all five classes. `Review complete: 19ed10d` (gitignored `review-issues.md`); merged to
  `main` at `1dad514`.
- **Platforms verified** (nightly `708c94ef0`, commit `19ed10d`, 2026-11-30; only memory and release notes after):
  - `win-x64`: workspace 640 / 0, gate 21 / 22 with the fixes uncommitted (publish dry run: dirty tree), 3.0.0's
    tests 86 / 0, C gate, Miri PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v3.0.0 0 / 0
    (S1) and 0 / 0 over 30,023 pairs of wasmtk's corpus (S3).
  - `linux-x64`: workspace 640 / 0 / 1 ignored, gate 22 / 22 (a clean clone), 3.0.0's tests 86 / 0, C gate, Miri
    PASSED, S2 64,603 / 0 / 0, carry-forward 0 / 0.
- **Checklist:** floor PATCH by behaviour (0 / 0) and MAJOR by the API (`Code::ir` removed, `Instr`'s fields and
  `Imm`'s payloads changed). Size: CLI 1,025,536 B (3.0.0 built today the same way: 915,968, +12.0%), DLL 661,504 B
  (583,680, +13.3%) — `opt-level = "s"` measured +11.2% / +11.1% on its own. Speed (bench, three A/B rounds): cold
  start 1.80–1.81 ms (2.50–2.59), steady 322–404 Mops/s (271–283), toy cold start within noise. Both binaries import
  only Windows-provided DLLs; the CLI runs from an empty folder on a system-only `PATH`.
- **The run** (after the bump `3f6ae64`, pushed by `release.ts` after `gate --release` 26 / 26; the notes re-reviewed
  to EMPTY first, `Review complete: 8b1d7cb`): workflow run `46458609956`, all four jobs success (checks, tag,
  release, publish). Tag `v4.0.0` (annotated, `3f781ea`, by `github-actions[bot]`) on `3f6ae64`, read back with
  `ls-remote`; the Release page `v4.0.0` by `github-actions[bot]`, titled and filled from the CHANGELOG section (no
  assets); crates.io 4.0.0 for `wasmrt-core`, `wasmrt-capi` and `wasmrt`, none yanked, each published by trusted
  publishing from run `46458609956` at `3f6ae64` (read back 2026-11-30).
- **As a user (U10):** `cargo install wasmrt --version 4.0.0 --locked` into a scratch folder: `wasmrt --version`
  → `wasmrt 4.0.0 (abi 1)`; `wasmrt wat` then `wasmrt run add.wasm add 2 40` → `42`. Released surface recorded
  (`05a3193`).

### 3.0.0 — 2026-11-25 — wasmtime's refusals in its words, one-pass load, faster and leaner

A major release (owner, 2026-11-25: "release 3.0.0"). wasmtime's implementation limits (the measured-needed
set); decode and validation refusals in wasmtime's words and almost always at its offset (wasmparser 0.263's, credited);
decoding and validation in one pass, as wasmtime reads a module (`module::parse` / `Parsed::validate`); the
efficiency review (function calls ~3× faster, a large module's memory a third to two thirds lower); `pin` and `wat -o` write files whole (temp + rename)
and `pin` holds an OS file lock; the C ABI refuses a callback that re-enters its own store (was undefined
behaviour); gnu toolchains on both OSes, MSRV 1.100. Breaking: the Rust API's new fields and error variants
(three removed), the limits, the CLI's file writing, the MSRV (README Breaking Changes, six rows).

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** the release review over `v2.0.2..f17127e`, five classes in order: basic R1 (a new file created
  0600 on Unix), licensing L1 (README's component count), notes; hardening, security, privacy EMPTY. Fixed;
  re-review 1: one small issue (the DB read through the unresolved path), fixed; re-review 2 EMPTY.
  `Review complete:` at the notes commit (gitignored `review-issues.md`).
- **Platforms verified** (nightly `708c94ef0`, commit `10f032b`, 2026-11-25; only release notes after):
  - `win-x64`: workspace 634 / 0, gate 21 / 22 before the commit (publish dry run: dirty tree), 2.0.2's tests
    72 / 0, C gate, Miri PASSED, S2 64,603 / 0 / 0 over 288 (0 regressed), carry-forward vs v2.0.2 0 / 0 (S1) and
    0 / 0 over 30,023 pairs of wasmtk's corpus (S3).
  - `linux-x64`: workspace 634 / 0, gate 21 / 22 (same), 2.0.2's tests 71 / 0, C gate, Miri PASSED, S2 64,603 /
    0 / 0, carry-forward 0 / 0.
- **Checklist:** floor PATCH by behaviour (0 / 0) and MAJOR by the API (new fields, removed variants). Size: CLI
  915,968 B (2.0.2 built today the same way: 845,824, +8.3%), DLL 583,680 B (536,064, +8.9%) — the refusal
  sentences and limits, the one-pass load beside the kept two-pass API, the CLI's safe writes. Speed (bench, three
  A/B rounds): cold start 3.2–3.9 ms (4.1–4.4), steady 192–223 Mops/s (166–181), toy cold start within noise.
  Both binaries import only Windows-provided DLLs; the CLI runs from an empty folder on a system-only `PATH`.
- **The run** (after the bump `6f18955`, pushed by `release.ts` after `gate --release` 26 / 26): workflow run
  `45681894710`, all four jobs success (checks, tag, release, publish). Tag `v3.0.0` on `6f18955` (annotated,
  read back with `ls-remote`); the Release page `v3.0.0` by `github-actions[bot]`, titled from the CHANGELOG
  section; crates.io 3.0.0 for `wasmrt-core`, `wasmrt-capi` and `wasmrt`, none yanked (read back 2026-11-25).
- **As a user (U10):** `cargo install wasmrt --version 3.0.0 --locked` into a scratch folder: `wasmrt --version`
  → `wasmrt 3.0.0 (abi 1)`; `wasmrt wat` then `wasmrt run add.wasm add 2 40` → `42`. Released surface recorded
  (`e79ed16`).

### 2.0.2 — 2026-11-19 — licence texts in every crate; the first release under the H37 review

The first release reviewed under the five-class standard (H37; owner's "option B", restarting 2.0.2
after the H35 rounds). Runtime behaviour unchanged. Fixed: no published crate had carried a licence
text or NOTICE (L1) — all three now ship `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE` and `third_party/`,
held equal to the root by `licence-copies.ts`. Release tooling: `bump.ts` restores the version files
when it fails (H1), every release subprocess has a time limit (H2), `release.ts` reads every page of
crates.io's list (B-h1); a README privacy statement (P3). CI only publishes; every gate is local.
The owner kept the release approval local — no GitHub environment (S1, the accepted risk:
`releasing.md` § Repository settings); rulesets on `main` and `v*` tags set.

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** `Review complete: f945956` (gitignored `review-issues.md`). First review: B1, H1, H2,
  L1, S1, P3 accepted (plus sibling notes); re-review 1: R-B1, R-S1; re-review 2: empty in all five
  classes. S1 then closed by the owner's decision (the workflow back to the reviewed bytes).
- **Platforms verified** (nightly `708c94ef0`, commit `76ca5a0`, 2026-11-19; no code changed after):
  - `win-x64`: gate 21 / 21 (workspace tests 608 / 0 / 1; v2.0.1's 70 / 0), S2 64,603 / 0 / 0 over
    288 (0 regressed), carry-forward vs v2.0.1 0 / 0 (patch), Miri 33 / 33.
  - `linux-x64`: gate 21 / 21 (607 / 0 / 1 — one test is `#[cfg(windows)]`; v2.0.1's 69 / 0), S2
    64,603 / 0 / 0, carry-forward 0 / 0, Miri PASSED.
- **Checklist:** floor PATCH (`bump.ts patch --dry-run`: surface 0 / 0, semver patch ×2, behaviour
  0 / 0, v2.0.1's tests 70 / 0). Size: CLI 845,824 B, DLL 536,064 B — byte-identical to v2.0.1 built
  the same way today (sha256 compared), so speed unchanged by construction; 2.0.1's recorded
  535,552 B DLL is not reproduced by 2.0.1 itself today. Both binaries import only Windows-provided
  DLLs; the CLI runs from an empty folder on a system-only `PATH`. ROADMAP has no 2.0.2 row
  (review-gate allows only release notes after the reviewed commit).
- **Trial of the changed `release.yml`:** `main` `80891c6`, run 44642273945 — `checks` green, the
  rest skipped (version 2.0.1).
- **The release run.** Owner: "release" (2026-11-19). `bump.ts patch` → `bump to v2.0.2`;
  `release.ts` refused twice before pushing — (1) `review-gate.ts` counted the bump's internal pin as
  unreviewed: fixed in `166e918`, the bump undone and remade (`b3fb838`), `Review complete:` moved
  `f945956` → `166e918` (only gate scripts changed); (2) `prev-tag-tests.ts`'s cleanup hit a
  transient Windows lock (`EBUSY`) after its tests ran (open issue I9) — retried unchanged; (3) green,
  `main` pushed = `b3fb838` (read back).
- **✅ PUBLISHED 2026-11-20 (UTC)**: run 44643955150, all four jobs success. Tag `v2.0.2` (annotated,
  CI's) peels to `b3fb838`. Release page `v2.0.2` by **`github-actions[bot]`**, not a draft, titled
  from the CHANGELOG heading. crates.io: wasmrt-core, wasmrt-capi, wasmrt at 2.0.2, not yanked,
  `MIT OR Apache-2.0` (API; created 00:13:07–00:13:12 UTC) — the first publish through trusted
  publishing from CI. The published `wasmrt-core-2.0.2.crate` holds `LICENSE-MIT`, `LICENSE-APACHE`,
  `NOTICE`, `third_party/LICENSES.md`, `third_party/wabt/LICENSE` (L1 reached users) and
  `.cargo_vcs_info.json` sha1 `b3fb838`. As a user (U10): `cargo install wasmrt --version 2.0.2` in a
  scratch root → `wasmrt 2.0.2 (abi 1)`, twice (2026-11-19 and 11-20). Step 9: `surface/released.txt`
  re-recorded from the tag (`9cd567c`), only its `released-as` line changed. The floor since is PATCH.

*Releases 2.0.1 back to 0.1.0: [archive/release-to-2.0.1.md](archive/release-to-2.0.1.md).*
