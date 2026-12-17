# release — 4.1.0, 4.0.0 and 3.0.0

Moved verbatim from `release.md` on 2026-12-17 (its size limit): 4.0.0 and 3.0.0 first, 4.1.0 after 5.1.2. Newest first.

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
