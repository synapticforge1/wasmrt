# STATE: wasmrt

Updated: 2026-11-30, after the 4.1.0 review completed and `review-4.1.0` was merged to `main`

## Version
- Released: 4.0.0 on 2026-11-30 (UTC); tag `v4.0.0` on `3f6ae64`, crates.io (all three crates, trusted publishing),
  Release page by CI (run `46458609956`); read back as a user (`cargo install wasmrt --version 4.0.0` →
  `wasmrt 4.0.0 (abi 1)`); released surface `05a3193`
- Previous: 3.0.0 on 2026-11-25. Working branch: `main` (`review-4.1.0` merged at `aea3723`, deleted on GitHub and locally)
- Unreleased: W10 (rsxtk's C56 and C57), committed (`519d947`, surface `2fefdb4`) and pushed; one additive API
  (`WasiCtx::inherit_stdin`), so the next release is MINOR (4.1.0)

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
  gate (review-process.md §1a); sent to wazmrt as workspace letter C55 (open)
- Workspace letters: C56, C57 (rsxtk → wasmrt) ANSWERED 2026-11-30 and C58 (wasmrt → wazmrt, the summed ceilings)
  written — uncommitted in the workspace, its session commits them; C50, C51, C55, C58 (to wazmrt, unanswered); C52
  (to binaryang) ANSWERED 2026-11-27 (open-work.md R1)
- Cleared 2026-11-30: `._target` (a macOS AppleDouble file) and a Mac-built `target/` (122 MB, `apple-darwin`) in
  the repo root, both from 2026-11-28; the wasip1 CLI build and a wasip1 debug check folder in the shared target dir

## Review
- The 4.0.0 review over `v3.0.0..c64459a` (2026-11-30): B1, B2 (basic, docs) fixed; the re-review EMPTY in all five
  classes; the full suite PASSED on win-x64 and linux-x64 (WSL Ubuntu 26.04.1); the release notes re-reviewed
  EMPTY. `Review complete: 8b1d7cb` (review-issues.md, gitignored).
- The 4.1.0 review over `v4.0.0..4254d2e` (2026-11-30, branch `review-4.1.0`): B1 (the C ABI's `inherit_stdin` had no
  test) fixed in `ded1f7c`; B2 (wazmrt disagreements) recorded in divergences.md and letter C58; the re-review EMPTY
  in all five classes; the full suite PASSED on win-x64 and linux-x64 (WSL). COMPLETE: `Review complete:` at the
  pushed `review-4.1.0` (review-issues.md, gitignored); merged to `main` at `aea3723`
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md

## Next
1. W10: wazmrt's answer to C58, then 4.1.0 on the owner's "release" (level MINOR)
2. W9 (optional): item 9's unexplained 2-6% on compute-bound runs — measure on a quiet machine
3. R1 / C52: count binaryang's four D1 spellings as a MATCH, then close C52 — on the owner's word
4. `interop.md` (split 2026-11-25 into 12 files): ⏳ wazmrt mirrors it (R6); the §3.7 limits rows after C50

`bun scripts/check-cmem.ts` (2026-11-30): only the recorded exception (`best-practices-shared.md` line 114).

## Waiting on owner
- W9's call; R1's close; wazmrt's answers to C50, C51 (its mirror), C55 and C58

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
