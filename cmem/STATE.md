# STATE: wasmrt

Updated: 2026-12-17: 5.1.0 reviewed (`Review complete: 509e4bb`, both platforms green), notes written; releasing
(bump, release.ts, CI, read-back) once the owner's network update ends

## Version
- Released: 5.0.3 on 2026-12-04 (UTC); tag `v5.0.3` on `be05819`, crates.io ×3, run `47416258149`; read back as a
  user (`wasmrt 5.0.3 (abi 1)`); released surface `3fd1dcb`
- Previous: 5.0.2 on 2026-12-04. Working branch: `main`, at the review's fixes `509e4bb` (B1, B2, H1-H4, N1, F1 /
  contract v52) and the notes; origin at `6b71169`. Next: 5.1.0 (release.md's entry; the run's read-backs after CI)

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
  The workspace's edits from this project (H6's answer, C62's bullet, C63 closed, C64, the C65 and C66 answers, C67 to binaryang, C64 v50 and the C68 answer, 12-17) are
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
1. Release 5.1.0 (owner: "release"; floor MINOR): reviewed and recorded (release.md); left: push the notes, the
   notes re-review, `bump.ts minor`, `release.ts` (needs the network), CI, read back, `surface.ts --release-from`,
   then name the release in C68 and C64 (v52 for wazmrt). rsxtk re-measures and closes C65, C66 on it
2. W16 item 6, a register machine: a design for the owner first. C64: wazmrt mirrors v48-v52 (adding
   `interop-cli-position.md`), builds v49-v51 and notes v52; then wasmrt closes C64
3. W18, WASI preview 0 and 1 complete (open-work.md); then W19: its runner is built and measured (loaders.md)
4. W17, a Rust toolkit aligned with binaryang (design-w17-toolkit.md): scoped; P0 can start; P1 waits on binaryang's release tag (C67)
5. Letter H47: wasmrt released steps 1-3 in 5.0.0; wazmrt's part is left (the workspace's sweep)

## Waiting on owner
- Repository settings, owner-checked 2026-12-04: protection, access, keys, hooks, Actions (synapticforge1 only;
  "actions created by GitHub" left off: release.yml has no `uses:`), read-only workflow token, no Actions pull
  requests, Dependabot on, secret scanning with push protection on, crates.io as listed. The tag rule covers `v*`;
  and lets Actions create one: in force before 5.0.3 (owner, 12-17), whose `tag` job made `v5.0.3` (`github-actions[bot]`)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
