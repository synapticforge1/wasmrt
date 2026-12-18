# STATE: wasmrt

Updated: 2026-12-18: toward 5.2.0 (a MINOR). Pushed (owner, 12-18: "commit and push") through W20: `8c942d5`, `fe68918`,
`eb5bf4a` and their memory, ending with the commit that wrote this line. Before, `5ce688a`: `c6bb05f` W19 step 3 phase 1
(owner: "D1: in the runner, D2: yes, D3: Additive, D4: Build Phase 1 before W20"); before, `b23055b` (owner, 12-18: "fix the W18 gaps then fix the remaining items from W16, W17, and W19 before W20"):
W18's two gaps, W16 phases 2-3 (the stack loop removed), W17 P0 met, W19's levers; all checked (open-work.md); `5041d28` the surface (2 new).

## Version
- Released: 5.1.2 on 2026-12-17 (UTC); tag `v5.1.2` on `5096869`, crates.io ×3, run `50180948052`; read back as a
  user (`wasmrt 5.1.2 (abi 1)`); released surface `392f1b9`
- Previous: 5.1.1 on 2026-12-17 (tag on `ef636ea`). Working branch: `main`; pushed through W20 (below)
  (12-17: `a82560f` C71, W18, the spike; `d359d13` the surface; 12-18: `0a21858`, `b23055b`, `5041d28`; memory after each);
  then `c6bb05f` W19 step 3 phase 1, `a26525e` its surface (49 new), memory `7b71f36`, `a1c2a81`, `5ce688a`;
  then W20 (12-18): `8c942d5`, `0c1902d`, `fe68918`, `1c7e9e8`, `eb5bf4a`, `48dd1da`, and this memory commit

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
  `v5.1.2..` (C71, W18, the register machine, now the only interpreter) is NOT reviewed yet; the release review
  covers it.
  Earlier reviews (W12, W13, 5.0.0, 5.0.2, 5.1.0) are in release.md and review-issues.md.
- The 5.1.2 review over `v5.1.1..7444f14` (W16 item 6's scope, H49's headers, C66 H3 / H4, contract v53): B-F1,
  B-F2, H-F1, H-F2, then HR-F1 (the path cap); re-review 2 EMPTY; full suite PASSED on both (gate 25 / 25, 694 and
  696 / 0 / 1). The doc example and the notes re-reviewed EMPTY: `Review complete: 4170f98`; released as 5.1.2
- The review of `4f7401a..6bf1543` (12-17; bump, surface, memory): four classes empty; hardening H1 (`release.ts`'s
  package list by hand) fixed: it is compared with `cargo metadata`; re-review EMPTY (review-issues.md)

## Next
Owner, 12-17: "proceed with items 1 through 5 before we do the next release", W20 the sixth. Done: 1 (W18, its
gaps 12-18), 5, 2 (W16 item 6, all phases), W17 P0 (the register machine), W19's levers but step 3. Left:
1. W19 step 3: D1-D4 decided 12-18; phase 1 (virtual directory) in `c6bb05f` (design-w19-wasi-backend.md §7); phases 2-4, steps 2, 4, 5 later
2. W20 (owner, 12-18: "proceed with W20"): run, five changes built, all checks green, `8c942d5` (design-w20-speed.md);
   then A / B / C measured (§6): C kept (`fe68918`), A dropped, B built (`eb5bf4a`, 8-byte slots, `fib` −15%); D skipped (owner, 12-18); pushed.
   Next (owner, 12-18: "then try the closure compilation"): a closure-compilation spike, kept only on a measured gain
3. Then: a full review, release 5.2.0 (level the owner's), C71's answer. W17 P1-P6 wait on binaryang's tag (C67).
   Waiting on others: C66 and C65 (rsxtk closes), C64 (wazmrt mirrors v48-v54), H47 (wazmrt's part), C72
4. W21, not scheduled: guest stdout buffered when not a terminal, strictly first in first out (owner, 12-18)

## Waiting on owner
- Repository settings, owner-checked 2026-12-04: protection, access, keys, hooks, Actions (synapticforge1 only;
  "actions created by GitHub" left off: release.yml has no `uses:`), read-only workflow token, no Actions pull
  requests, Dependabot on, secret scanning with push protection on, crates.io as listed. The tag rule covers `v*`;
  and lets Actions create one: in force before 5.0.3 (owner, 12-17), whose `tag` job made `v5.0.3` (`github-actions[bot]`)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
