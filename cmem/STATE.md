# STATE: wasmrt

Updated: 2026-12-17: `--preload` built (contract v51, C68); W19 runner built, links modules; housekeeping
done; next release 5.1.0, not yet reviewed

## Version
- Released: 5.0.3 on 2026-12-04 (UTC); tag `v5.0.3` on `be05819`, crates.io ×3, run `47416258149`; read back as a
  user (`wasmrt 5.0.3 (abi 1)`); released surface `3fd1dcb`
- Previous: 5.0.2 on 2026-12-04. Working branch: `main`, pushed to `d7c7023`. Unreleased since `v5.0.3`: `85d2840`
  (below-floor notes), `8d5eb38` (W16 1-5, C66), `6de6ed5` (C64), `53a6bee` and `cf59754` (settings, Dependabot),
  `b721dd5` (H2, v50); then memory only, and the W19 runner with a docs-link fix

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
1. Release 5.1.0 (floor MINOR: `with_stdout_writer`, `with_stderr_writer`, `errno::PIPE`), on the owner's "release":
   the five-class review over `v5.0.3..HEAD`, then both platforms (the linux run is the first of the unix-only
   closed-stdout test, `cli_output_failures.rs`). It carries: the below-floor notes; W16 items 1-5 (−14 to −35% vs
   5.0.3, +17% size; design-w16 §5); C66 S1 (dir-fd escape by rename) and H1 (allocation aborts); contract v47 built,
   finding (a), and v49's `proc_exit` status as wasmtime's; C66 H2 (frames charged against `max_memory_bytes`,
   contract v50), the grow fix (`b721dd5`), the docs-link fix, `--preload` (v51), and `OutputWriter` (the writers
   had made `WasiCtx` lose Send / Sync / unwind-safety; `surface.ts` found it, now pinned by a test). rsxtk
   re-measures and closes C65, C66 on it
2. W16 item 6, a register machine: a design for the owner first. C64: wazmrt mirrors v48-v49 (adding
   `interop-cli-position.md`) and builds v49 and v50; then wasmrt closes C64
3. W18, WASI preview 0 and 1 complete (open-work.md); then W19: its runner is built and measured (loaders.md)
4. W17, a Rust toolkit aligned with binaryang (design-w17-toolkit.md): scoped; P0 can start; P1 waits on binaryang's release tag (C67)
5. Letter H47: wasmrt released steps 1-3 in 5.0.0; wazmrt's part is left (the workspace's sweep)

## Waiting on owner
- R4 (owner: "Fix item 5"): the GitHub Support request is written (`local/r4-github-support-request.md`); the owner files it.
- Repository settings, owner-checked 2026-12-04: protection, access, keys, hooks, Actions (synapticforge1 only;
  "actions created by GitHub" left off: release.yml has no `uses:`), read-only workflow token, no Actions pull
  requests, Dependabot on, secret scanning with push protection on, crates.io as listed. The tag rule covers `v*`;
  and lets Actions create one: in force before 5.0.3 (owner, 12-17), whose `tag` job made `v5.0.3` (`github-actions[bot]`)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
