# STATE: wasmrt

Updated: 2026-12-02, 5.0.1 in release: review complete (`2801ab0`), notes written; next the bump and `release.ts`

## Version
- Released: 5.0.0 on 2026-12-02 (UTC); tag `v5.0.0` on `85b94a8`, crates.io ×3, run `46972345135`; read back as a
  user; released surface `611b6d6`. Previous: 4.1.0 on 2026-11-30. Working branch: `main`
- In release: 5.0.1 (owner, 2026-12-02: "release", patch): the 5.0.0 reviews' notes (`b59dbfb`) and the licence
  copies (`2801ab0`); the five-class review EMPTY, the full suite's L1 fixed and re-reviewed EMPTY; `Review complete:
  2801ab0`; notes and release.md entry written

## Now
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
  workspace's). Contract v46 mirrored 2026-12-02 (v43 H47's rows, v44–v45 C50's, v46 C62's): 12 files sha256-equal. C52 CLOSED
  2026-12-02 by wasmrt (creator; R1 done). The workspace edits are uncommitted there; its session commits them

## Review
- The 5.0.0 review over `v4.1.0..c26cea0` (owner, 2026-12-01: "commit then review"; branch `review-5.0.0`): B1-B3
  (tests, comments) and H1 (a grow walked the instance: running totals now) fixed, uncommitted; H2 RECORDED (owner:
  a raised ceiling past host RAM aborts; security-model.md); P1, P2 rejected; the re-review EMPTY in all five; the
  full suite PASSED on win-x64 and linux-x64. Fixes `cb41a89`; `Review complete: cb41a89`. MERGED to `main`
  2026-12-01 (fast-forward to `bf45ce5`, pushed and read back; the branch deleted on GitHub and locally)
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md.
  The W12 review over `cb41a89..e08f269` (owner: "proceed with 1 to 3"): all five EMPTY, no fixes; the full suite
  PASSED on win-x64 and linux-x64 (gate 22 / 22 both). `Review complete: e08f269`.
- The review of `e08f269..0bc199b` (W13, R1, W9, H47 docs; owner, 2026-12-02: "review"; branch `review-w13`): B1 (an
  index past the rec group) and B2 (the descriptor clause rules) moved to decode in wasm-tools' words and order;
  "same finality" not adopted (divergences.md); the re-review EMPTY in all five; the full suite PASSED on win-x64 and
  linux-x64 (gate 21 / 22 both, the dry run refusing the then-uncommitted fix). `Review complete: b376948`

- The 5.0.1 review over `v5.0.0..85bc877` (owner, 2026-12-02: "release"; branch `review-5.0.1`, deleted after the
  fast-forward): EMPTY in all five; full suite 1 failed at the licence copies (L1), fixed `2801ab0`, re-review EMPTY,
  full suite 2 PASSED on win-x64 and linux-x64 (gate 23 / 23 both). `Review complete: 2801ab0`

## Next
1. Nothing for a release. Optional: W14 (open-work.md), a dispatch that keeps W9's 12% without aligning every branch
   target; the I-items in review-issues.md (all below the floor)
2. Letter H47: both runtimes have now released steps 1 and 2 (wasmrt 5.0.0); the workspace closes it
3. `interop.md`: contract v46, mirrored 2026-12-02 (12 files byte-identical in both); wazmrt holds the pen.
   check-cmem: line 114 of best-practices-shared.md; 2 in wazmrt's mirrored interop

## Waiting on owner
- Note 1 (GC bytes counted notional, stored as 16-byte values): compact array storage (efficiency redesign), a
  contract change to count stored bytes (letter to wazmrt), or leave as documented

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
