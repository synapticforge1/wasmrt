# STATE: wasmrt

Updated: 2026-12-02, W13, R1, W9 committed on `main` (`5446c21`, surface `afd4e11`), not pushed; a review of `e08f269..` is next

## Version
- Released: 4.1.0 on 2026-11-30 (UTC); tag `v4.1.0` on `0b00087`, crates.io (all three crates, trusted publishing),
  Release page by CI (run `46505977068`); read back as a user (`cargo install wasmrt --version 4.1.0` →
  `wasmrt 4.1.0 (abi 1)`; piped stdin reaches a guest); released surface `95cf594`
- Previous: 4.0.0 on 2026-11-30. Working branch: `main`
- Unreleased: W11 (H47 steps 1–2), `0574d39` + review fixes `cb41a89`, on `main`; `ResourceLimits` gains a
  public field, so the next release is MAJOR (5.0.0); the README's Breaking Changes table has its `_next release_` row

## Now
- W5, W7 CLOSED 2026-11-30 (lazy per-function decode `b07224e`; the wasip1 CLI writes files `635ac3e`)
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
  The W12 review over `cb41a89..e08f269` (owner: "proceed with 1 to 3"): all five EMPTY, no fixes; the full suite
  PASSED on win-x64 and linux-x64 (gate 22 / 22 both). `Review complete: e08f269`. ⚠️ No longer covers the tree:
  W13, R1, W9 (`5446c21`, surface `afd4e11`) change `crates/` and `.cargo/` — review `e08f269..` before release

## Next
1. 5.0.0 (MAJOR): W11, W12 reviewed; v46 mirrored 2026-12-02. W13 + R1 built (owner: "before" 5.0.0, "follow suit"),
   committed `5446c21` + surface `afd4e11` (not pushed): next a "review" of `e08f269..`, then "release"
2. W9 RESOLVED 2026-12-02: code layout, not item 9; 64-byte function alignment in `.cargo/config.toml` (open-work.md)
3. W13 (open-work.md): the declared-supertype refusals at decode, in wasm-tools' words and order; and R1 (C52)
4. `interop.md`: contract v46, mirrored 2026-12-02 (12 files byte-identical in both); wazmrt holds the pen. W12
   (letter C62, AGREED 2026-12-01): subtype depth 63 and 100 memories, BUILT and committed, IN 5.0.0 (owner);
   v46 mirrored and run on both (open-work.md). check-cmem: only `best-practices-shared.md` line 114

## Waiting on owner
- "review" of `e08f269..` (W13, R1, W9; Linux and Miri not yet run), then "release" 5.0.0
- Whether to remove the toolchain `1.100.0-x86_64-pc-windows-gnu` rustup auto-installed 2026-12-02 (same as stable)
- (W9 done: owner chose 64-byte function alignment, +3.6% CLI size)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
