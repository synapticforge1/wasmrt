# STATE: wasmrt

Updated: 2026-12-04, 5.0.2 in release: review complete (`6f3d463`), notes written; next the bump and `release.ts`

## Version
- Released: 5.0.1 on 2026-12-02 (UTC); tag `v5.0.1` on `3b95e7b`, crates.io ×3 (trusted publishing), Release page
  by CI (run `46990793690`); read back as a user (`cargo install wasmrt --version 5.0.1` → `wasmrt 5.0.1 (abi 1)`);
  released surface `a7b9a18`
- Previous: 5.0.0 on 2026-12-02. Working branch: `main`
- In release: 5.0.2 (owner, 2026-12-04: "release", patch): W15 (GC fields at declared widths), W14 (a hot first
  match), GC slots, "unknown type" offsets and words, P1 (no machine path), the re-pin; review complete `6f3d463`;
  notes and release.md entry written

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
- Open issues: none at or above the floor; recorded notes not acted on are in review-issues.md and open-work.md.
  Earlier reviews (W12, W13, 5.0.0) are in release.md and review-issues.md.
- The 5.0.1 review over `v5.0.0..85bc877` (owner, 2026-12-02: "release"; branch `review-5.0.1`, deleted after the
  fast-forward): EMPTY in all five; full suite 1 failed at the licence copies (L1), fixed `2801ab0`, re-review EMPTY,
  full suite 2 PASSED on win-x64 and linux-x64 (gate 23 / 23 both). `Review complete: 2801ab0`
- The 5.0.2 review over `v5.0.1..379398c` (owner, 2026-12-04: "release"): B1, B2, H1 fixed (`8a3eb4f`), re-review
  EMPTY, full suite green; S1 (release step 1a) led to the GC slots and W14 (owner), reviewed `8a3eb4f..6f3d463`: EMPTY
  in all five; full suite PASSED on win-x64 and linux-x64 (gate 24 / 24, 665 / 0 / 1 both). `Review complete: 6f3d463`

## Next
1. Release 5.0.2: notes re-review, `bump.ts patch`, `release.ts`, CI, U10, surface. Then W14 / W15 to the open-work
   archive. Owner's calls raised: drop the 64-byte function alignment (W14 made it buy nothing; ~37 KB), H1's wide-host
   table outside the charge (as designed), repository settings (the security review). Letter C63 (wasmrt → wazmrt,
   2026-12-04): the descriptor slot's charge (workspace edit, uncommitted there)
2. Letter H47: wasmrt released steps 1-3 in 5.0.0; wazmrt's part is left (the workspace's sweep); C62's wasmrt bullet
   marked released (workspace edit, uncommitted there)
3. `interop.md`: contract v46, mirrored 2026-12-02 (12 files byte-identical in both); wazmrt holds the pen.
   check-cmem: line 114 of best-practices-shared.md; 2 in wazmrt's mirrored interop

## Waiting on owner
- Decided 2026-12-04 and done: W15 and W14 built (owner); the CPU model not a privacy item; P1 fixed (`binary-paths.ts`)
- 2026-12-04: H6 answered (late; workspace edit, uncommitted there); definitions re-pinned to binaryang `v4.2.0` (data
  byte-identical to `v2.2.0`; labels in PIN.json, definitions.rs, tables.rs, the ledger)

## Read next
- open-work.md: the open list
- review-issues.md (gitignored): the review log
