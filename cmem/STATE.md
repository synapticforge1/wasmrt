# STATE: wasmrt

Updated: 2026-12-01, after H47 steps 1 and 2 were committed (W11; 5.0.0 when released)

## Version
- Released: 4.1.0 on 2026-11-30 (UTC); tag `v4.1.0` on `0b00087`, crates.io (all three crates, trusted publishing),
  Release page by CI (run `46505977068`); read back as a user (`cargo install wasmrt --version 4.1.0` →
  `wasmrt 4.1.0 (abi 1)`; piped stdin reaches a guest); released surface `95cf594`
- Previous: 4.0.0 on 2026-11-30. Working branch: `main`
- Unreleased: W11 (H47 steps 1–2), committed (`0574d39`, surface `c6e0652`), not pushed; `ResourceLimits` gains a
  public field, so the next release is MAJOR (5.0.0); the README's Breaking Changes table has its `_next release_` row

## Now
- W5 CLOSED 2026-11-30: item 9, lazy per-function decode, `b07224e` (peak memory 6-55% lower, compute-bound runs
  2-6% slower; W5 "ITEM 9 BUILT", now in the gitignored `cmem/local/review-issues-archive.md`)
- W7 CLOSED 2026-11-30: the CLI built for wasip1 writes files, `635ac3e` (verified under wasmrt and wasmtime)
- Toolchains (owner, 2026-11-24): gnu on both OSes, the same versions — stable 1.100.0 (the MSRV, `rust-version`)
  and `nightly-2026-11-04` (pinned in `rust-toolchain.toml` and release.yml, the default); gnullvm dropped. Never
  changed unasked (working-rules.md)
- Platform runs (letter H46, 2026-11-29): in a test clone through `../workspace/tools/test-clone.ts`, never on the
  drive (platforms.md § "How a platform run is made"); wasmrt needs no `cmem/local/test-inputs.txt`
- Owner words (letter H44, 2026-11-27): "commit", "push" (the working branch), "merge to main", "release"
  (working-rules.md § Owner commands)
- Review rule (🔒 owner, 2026-11-30): the first check of every review rebuilds the C ABI from HEAD and runs its
  gate (review-process.md §1a); wazmrt adopted it too (letter C55, closed 2026-12-01)
- Workspace letters (2026-12-01): wazmrt answered C51, C55, C58 and H47. wasmrt CLOSED C51, C55, C58 as their creator
  (C58 verified by running both runtimes; contract v42 mirrored); H47 AGREED by both (open-work.md R8). Still open:
  C50 and C61 (to wazmrt, unanswered; C61 = W11's numbers for v43); C52 (to binaryang) answered, close on the owner's
  word (R1). The workspace edits are
  uncommitted there; its session commits them
- Cleared 2026-11-30: `._target` (a macOS AppleDouble file) and a Mac-built `target/` (122 MB, `apple-darwin`) in
  the repo root, both from 2026-11-28; the wasip1 CLI build and a wasip1 debug check folder in the shared target dir

## Review
- The 4.0.0 review over `v3.0.0..c64459a` (2026-11-30): B1, B2 (basic, docs) fixed; the re-review EMPTY in all five
  classes; the full suite PASSED on win-x64 and linux-x64 (WSL Ubuntu 26.04.1); the release notes re-reviewed
  EMPTY. `Review complete: 8b1d7cb` (review-issues.md, gitignored).
- The 4.1.0 review over `v4.0.0..4254d2e` (2026-11-30, branch `review-4.1.0`): B1 (the C ABI's `inherit_stdin` had no
  test) fixed in `ded1f7c`; B2 (wazmrt disagreements) recorded in divergences.md and letter C58; the re-review EMPTY
  in all five classes; the full suite PASSED on win-x64 and linux-x64 (WSL); the release notes re-reviewed EMPTY.
  `Review complete: 152c315` (review-issues.md, gitignored). The next release's review covers `v4.1.0..`
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md

## Next
1. W11, before 5.0.0: wazmrt's answer to C61 (the 256 MiB
   GC default) and the v43 rows (mirrored), a review over `v4.1.0..`, the linux-x64 run, a release
2. W9 (optional): item 9's unexplained 2-6% on compute-bound runs — measure on a quiet machine
3. R1 / C52: count binaryang's four D1 spellings as a MATCH, then close C52 — on the owner's word
4. `interop.md`: contract v42, mirrored (12 files byte-identical in both); v43 (H47's rows) comes from wazmrt; C50 open

`bun scripts/check-cmem.ts` (2026-11-30): only the recorded exception (`best-practices-shared.md` line 114).

## Waiting on owner
- "push" (main is ahead of GitHub); W9's call; R1's close; wazmrt's answers to C50 and C61

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
