# STATE: wasmrt

Updated: 2026-12-04, after 5.0.3: W16 items 1-5 and C66 S1/H1 committed (`8d5eb38`), unpushed, unreleased

## Version
- Released: 5.0.3 on 2026-12-04 (UTC); tag `v5.0.3` on `be05819`, crates.io ×3, run `47416258149`; read back as a
  user (`wasmrt 5.0.3 (abi 1)`); released surface `3fd1dcb`
- Previous: 5.0.2 on 2026-12-04. Working branch: `main`. Unreleased: `85d2840` (below-floor notes), `8d5eb38` (W16 1-5, C66); not pushed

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
- Workspace letters: wasmrt closed C50, C51, C55, C58, C61 (2026-12-01), C52 (12-02) and C63 (12-04) as their creator.
  The workspace's edits from this project (H6's answer, C62's bullet, C63 closed, C64, the C65 and C66 answers) are
  uncommitted there; the workspace session commits them
## Review
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md.
  Earlier reviews (W12, W13, 5.0.0) are in release.md and review-issues.md.
- The 5.0.2 review over `v5.0.1..379398c` (owner, 2026-12-04: "release"): B1, B2, H1 fixed (`8a3eb4f`), re-review
  EMPTY, full suite green; S1 (release step 1a) led to the GC slots and W14 (owner), reviewed `8a3eb4f..6f3d463`: EMPTY
  in all five; full suite PASSED on win-x64 and linux-x64 (gate 24 / 24, 665 / 0 / 1 both). `Review complete: 6f3d463`
- The 5.0.3 review over `v5.0.2..a837887` (the alignment flag): EMPTY in all five; full suite PASSED on both (gate
  24 / 24, 665 / 0 / 1). `Review complete: a837887`

## Next
1. The below-floor batch DONE (open-work.md "Notes"; unreleased): I3 closed by measuring, N1 and N2 fixed, the rest
   already fixed in `b560f42`; I4 open by design.
   W16 (C65, speed) items 1-5 BUILT (`8d5eb38`): −14 to −35% vs 5.0.3, +17% size (design-w16 §5); item 6, a
   register machine, goes to the owner as a design. C66 (rsxtk) S1 (dir-fd escape by rename) and H1 (allocation
   aborts) FIXED with tests (`8d5eb38`). C65 and C66 answered (one bullet each); rsxtk re-measures and closes them
   on the release. All of it ships in the next release (floor PATCH → 5.0.4), not yet reviewed: "release" runs the
   five-class review over `v5.0.3..HEAD` first
2. C64 — the contract's pen is wasmrt's (owner, 2026-12-04; wazmrt agreed). DONE in wasmrt's copy, uncommitted: v47
   mirrored and built (§2.3 write failure → exit 1), finding (a) built (start-function `proc_exit`), (b)-(d) met;
   v48 written (record-only, wasmrt leads); v49 (`proc_exit` status as wasmtime's, owner) written and built. Waits on
   wazmrt mirroring v48-v49; then wasmrt closes C64. The floor is now
   MINOR (3 additions to `wasmrt-core`), so the next release is 5.1.0
3. Letter H47: wasmrt released steps 1-3 in 5.0.0; wazmrt's part is left (the workspace's sweep).
   check-cmem: line 114 of best-practices-shared.md; 2 in the mirrored interop files (fixed when wasmrt writes v48)

## Waiting on owner
- R4 (owner: "Fix item 5"): the GitHub Support request is written (`local/r4-github-support-request.md`); the owner
  files it.
- Repository settings, owner-checked 2026-12-04: protection, access, keys, hooks, Actions (synapticforge1 only;
  "actions created by GitHub" left off: release.yml has no `uses:`), read-only workflow token, no Actions pull
  requests, Dependabot on, secret scanning with push protection on, crates.io as listed. The tag rule covers `v*`;
  ⚠️ whether it lets Actions CREATE one shows at 5.1.0's `tag` job (fails cleanly; fix the rule, re-run)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
