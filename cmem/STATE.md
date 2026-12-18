# STATE: wasmrt

Updated: 2026-12-17: after 5.1.2, toward 5.2.0 (a MINOR: the surface gained 20 items): C71's four fixes, W18
(WASI preview 0 and 1 complete, contract v54), W16's register-machine spike (passed: 2.3-2.9x), the headroom fix

## Version
- Released: 5.1.2 on 2026-12-17 (UTC); tag `v5.1.2` on `5096869`, crates.io ×3, run `50180948052`; read back as a
  user (`wasmrt 5.1.2 (abi 1)`); released surface `392f1b9`
- Previous: 5.1.1 on 2026-12-17 (tag on `ef636ea`). Working branch: `main`; pushed (after 5.1.2: the surface
  `392f1b9` and the release record)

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
  to binaryang, C64 v50, the C68 answer, the 5.1.0 bullets in C64, C65, C66 and C68, H49's audit and its "done", the C66 addendum-2 answer (H3, H4, v53) and its 5.1.2 bullet,
  12-17; C72 to wazmrt and its correspondence line) are uncommitted there; the workspace session commits them
- H49 (owner, 12-17: "yes"): every test, script, example and fixture source carries the SPDX line, checked by
  `scripts/headers.ts` in the gate; the behaviour corpus has a generated PROVENANCE.md (licensing.md)
## Review
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md.
  Earlier reviews (W12, W13, 5.0.0, 5.0.2) are in release.md and review-issues.md.
- The 5.1.2 review over `v5.1.1..7444f14` (W16 item 6's scope, H49's headers, C66 H3 / H4, contract v53): B-F1,
  B-F2, H-F1, H-F2, then HR-F1 (the path cap); re-review 2 EMPTY; full suite PASSED on both (gate 25 / 25, 694 and
  696 / 0 / 1). The doc example and the notes re-reviewed EMPTY: `Review complete: 4170f98`; released as 5.1.2
- The 5.1.0 review over `v5.0.3..6b71169`: B1, B2, H1-H4, N1, F1 (contract v52), then R1 at release (release.md);
  full suite PASSED on both (gate 24 / 24, 685 and 687 / 0 / 1). `Review complete: 4f7401a`
- The review of `4f7401a..6bf1543` (12-17; bump, surface, memory): four classes empty; hardening H1 (`release.ts`'s
  package list by hand) fixed: it is compared with `cargo metadata`; re-review EMPTY (review-issues.md)

## Next
Owner, 12-17: "proceed with items 1 through 5 before we do the next release", W20 added as the sixth. Done: 1
(W18), 5 (the below-floor notes), and item 2's spike gate. Left, in order:
1. W16 item 6, phases 1-3 of the register machine (open-work.md; design-w16-register-machine.md); first, how
   many functions the spike lowers in the Rust workloads
2. W17 P0 (fuse the `if`-shaped loop); P1 waits on binaryang's release tag (C67)
3. W19's levers for `wasmrt-web` (loaders.md)
4. W20: wasmrt against wasmtime over the test files (`scripts/speed.ts`; its `--wasmtime` must name the real
   executable, not a package manager's shim), then the gaps and memory
5. Then: the surface re-baseline (committed), a full review, release 5.2.0 (level the owner's), C71's answer.
   Waiting on others: C66 and C65 (rsxtk closes), C64 (wazmrt mirrors v48-v54), H47 (wazmrt's part), C72

## Waiting on owner
- Repository settings, owner-checked 2026-12-04: protection, access, keys, hooks, Actions (synapticforge1 only;
  "actions created by GitHub" left off: release.yml has no `uses:`), read-only workflow token, no Actions pull
  requests, Dependabot on, secret scanning with push protection on, crates.io as listed. The tag rule covers `v*`;
  and lets Actions create one: in force before 5.0.3 (owner, 12-17), whose `tag` job made `v5.0.3` (`github-actions[bot]`)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
