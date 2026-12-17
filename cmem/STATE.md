# STATE: wasmrt

Updated: 2026-12-17: the `Linker` doc example runs (was `ignore`, the "1 ignored"): 695 / 0 / 0; uncommitted on
`review-5.1.2`, after the review COMPLETE at `8ea3086`, so it needs a re-review before the 5.1.2 release

## Version
- Released: 5.1.1 on 2026-12-17 (UTC); tag `v5.1.1` on `ef636ea`, crates.io ×3, run `50147788520`; read back as a
  user (`wasmrt 5.1.1 (abi 1)`); released surface `6d2ca29`
- Previous: 5.1.0 on 2026-12-17 (tag on `4a4a7f6`). Working branch: `main`; pushed; origin = `main` (after 5.1.1:
  the surface `6d2ca29` and the release record `48001ed`)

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
  The workspace's edits from this project (H6's answer, C62's bullet, C63 closed, C64, the C65 and C66 answers, C67
  to binaryang, C64 v50, the C68 answer, the 5.1.0 bullets in C64, C65, C66 and C68, H49's audit and its "done", the C66 addendum-2 answer (H3, H4, v53),
  12-17) are uncommitted there; the workspace session commits them
- H49 (owner, 12-17: "yes"): every test, script, example and fixture source carries the SPDX line, checked by
  `scripts/headers.ts` in the gate; the behaviour corpus has a generated PROVENANCE.md (licensing.md)
## Review
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md.
  Earlier reviews (W12, W13, 5.0.0, 5.0.2) are in release.md and review-issues.md.
- The 5.1.2 review over `v5.1.1..7444f14` (W16 item 6's scope, H49's headers, C66 H3 / H4, contract v53), branch
  `review-5.1.2`: B-F1, B-F2, H-F1, H-F2 (bounded file and stdio iovec paths; GC arrays and `random_get` fallible),
  then HR-F1 (guest path capped at 128 KiB, NAMETOOLONG); re-review 2 EMPTY in all five; full suite PASSED on both
  (gate 25 / 25, 694 and 696 / 0 / 1, S2, S1 / S3 patch, Miri). `Review complete: 8ea3086`; merge is the owner's word
- The 5.1.0 review over `v5.0.3..6b71169`: B1, B2, H1-H4, N1, F1 (contract v52), then R1 at release (release.md);
  full suite PASSED on both (gate 24 / 24, 685 and 687 / 0 / 1). `Review complete: 4f7401a`
- The review of `4f7401a..6bf1543` (12-17; bump, surface, memory): four classes empty; hardening H1 (`release.ts`'s
  package list by hand) fixed: it is compared with `cargo metadata`; re-review EMPTY (review-issues.md)
- The 5.0.3 review over `v5.0.2..a837887` (the alignment flag): EMPTY in all five; full suite PASSED on both (gate
  24 / 24, 665 / 0 / 1). `Review complete: a837887`

## Next
1. C66 H3 / H4: reviewed, suite passed (above); next a re-review of the doc example, merge, a PATCH release, answer C66.
   Below the floor (open-work.md): `main.rs` comments on a closed stdout; WSL `~/rt`. rsxtk closes C65
2. W18, WASI preview 0 and 1 complete (open-work.md)
3. Then W16 item 6's spike (owner, 12-17: after W18; go on at 1.5x or better; design-w16-register-machine.md §7);
   then W19's next levers (loaders.md). C64: wazmrt mirrors v48-v53, builds v49-v51, notes v52 and v53 (v53, 12-17: a table entry's 8 bytes are notional, record-only); then wasmrt closes it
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
