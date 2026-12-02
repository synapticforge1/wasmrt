# STATE: wasmrt

Updated: 2026-12-01, W12 (letter C62) committed on `main` (`3cb1b84`, surface `2b2c562`) and pushed; its review next

## Version
- Released: 4.1.0 on 2026-11-30 (UTC); tag `v4.1.0` on `0b00087`, crates.io (all three crates, trusted publishing),
  Release page by CI (run `46505977068`); read back as a user (`cargo install wasmrt --version 4.1.0` →
  `wasmrt 4.1.0 (abi 1)`; piped stdin reaches a guest); released surface `95cf594`
- Previous: 4.0.0 on 2026-11-30. Working branch: `main`
- Unreleased: W11 (H47 steps 1–2), `0574d39` + review fixes `cb41a89`, on `main`; `ResourceLimits` gains a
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
- Workspace letters (2026-12-01): wasmrt CLOSED C50, C51, C55, C58 and C61 as their creator, C50 / C58 / C61 verified
  by running both runtimes (wazmrt built from its pushed `a0dec9b`); H47 agreed and built by both (its close is the
  workspace's). Contract v45 mirrored (v43 H47's rows, v44–v45 C50's): 12 files sha256-equal. Still open: C52 (to
  binaryang) answered, close on the owner's word (R1). The workspace edits are uncommitted there; its session
  commits them

## Review
- The 4.0.0 review (2026-11-30): complete at `8b1d7cb`; its log is in the gitignored `cmem/local/review-issues-archive.md`.
- The 4.1.0 review over `v4.0.0..4254d2e` (2026-11-30, branch `review-4.1.0`): B1 (the C ABI's `inherit_stdin` had no
  test) fixed in `ded1f7c`; B2 (wazmrt disagreements) recorded in divergences.md and letter C58; the re-review EMPTY
  in all five classes; the full suite PASSED on win-x64 and linux-x64 (WSL); the release notes re-reviewed EMPTY.
  `Review complete: 152c315` (review-issues.md, gitignored). The next release's review covers `v4.1.0..`
- The 5.0.0 review over `v4.1.0..c26cea0` (owner, 2026-12-01: "commit then review"; branch `review-5.0.0`): B1-B3
  (tests, comments) and H1 (a grow walked the instance: running totals now) fixed, uncommitted; H2 RECORDED (owner:
  a raised ceiling past host RAM aborts; security-model.md); P1, P2 rejected; the re-review EMPTY in all five; the
  full suite PASSED on win-x64 and linux-x64. Fixes `cb41a89`; `Review complete: cb41a89`. MERGED to `main`
  2026-12-01 (fast-forward to `bf45ce5`, pushed and read back; the branch deleted on GitHub and locally)
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md.
  ⚠️ The mark `cb41a89` no longer covers HEAD (review-gate.ts names W12's files): review `cb41a89..` before release

## Next
1. W11: reviewed (`cb41a89`), merged to `main`; W12 (below) needs a review of its diff before 5.0.0 (MAJOR)
2. W9 (optional): item 9's unexplained 2-6% on compute-bound runs — measure on a quiet machine
3. R1 / C52: count binaryang's four D1 spellings as a MATCH, then close C52 — on the owner's word
4. `interop.md`: contract v45, mirrored 2026-12-01 (12 files byte-identical in both); wazmrt holds the pen. W12
   (letter C62, AGREED 2026-12-01): subtype depth 63 and 100 memories, BUILT and committed, IN 5.0.0 (owner);
   5.0.0 waits for wazmrt's v46 mirrored (open-work.md). check-cmem: only `best-practices-shared.md` line 114

## Waiting on owner
- W9's call; R1's close; "review" for W12, then "release" for 5.0.0 (after wazmrt's v46 is mirrored)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
