# STATE: wasmrt

Updated: 2026-11-30, after the 4.0.0 review completed (win-x64 and linux-x64), on branch `review-4.0.0`

## Version
- Released: 3.0.0 on 2026-11-25 (UTC); tag `v3.0.0` on `6f18955`, crates.io (all three crates), Release page by CI
  (run `45681894710`); read back as a user (`cargo install wasmrt --version 3.0.0` → `wasmrt 3.0.0 (abi 1)`)
- Previous: 2.0.2 on 2026-11-20. Working branch: `review-4.0.0` (pushed to its own branch on GitHub, 2026-11-30;
  `main` is at `c64459a`)
- Unreleased: W5 and W7 on `main` (`c64459a`, pushed); the review's fixes and notes on `review-4.0.0` (pushed). Two public-API changes — a 32-byte `Instr` (`6373cb9`,
  surface `c8b70ee`) and decoding on first call (`b07224e`, surface `f64be91`) — so the next release is MAJOR
  (4.0.0); the README's Breaking Changes table has a `_next release_` row for each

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
- Workspace letters: H44, H46 ANSWERED 2026-11-30 (bullets appended in the workspace's letters, uncommitted there:
  the workspace session commits them); C50, C51 (to wazmrt, unanswered); C52 (to binaryang) ANSWERED 2026-11-27
  (open-work.md R1)
- Cleared 2026-11-30: `._target` (a macOS AppleDouble file) and a Mac-built `target/` (122 MB, `apple-darwin`) in
  the repo root, both from 2026-11-28; the wasip1 CLI build and a wasip1 debug check folder in the shared target dir

## Review
- The 4.0.0 review over `v3.0.0..c64459a` (2026-11-30, branch `review-4.0.0`): B1, B2 (basic, docs) fixed; the
  re-review EMPTY in all five classes; the full suite PASSED on win-x64 and linux-x64 (WSL Ubuntu 26.04.1, all 22
  gate steps). COMPLETE: `Review complete: 19ed10d` (review-issues.md, gitignored); `review-4.0.0` not yet merged
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md

## Next
1. W8, before 4.0.0: "merge to main" (`review-4.0.0`), then the release flow (the level is MAJOR)
2. R1 / C52: count binaryang's four D1 spellings as a MATCH, then close C52 — on the owner's word
3. `interop.md` (split 2026-11-25 into 12 files): ⏳ wazmrt mirrors it (R6); the §3.7 limits rows after C50

`bun scripts/check-cmem.ts` (2026-11-30): only the recorded exception (`best-practices-shared.md` line 114).

## Waiting on owner
- "push" / "release" for 4.0.0; R1's close; wazmrt's answer to C50 and its mirror of C51

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
