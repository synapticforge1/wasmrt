# release-2.0.2.md — the release record of 2.0.2

Moved verbatim from [../release.md](../release.md) § "Release History" on 2026-12-04 (the file passed its size
limit at 5.0.2); every claim as it was written. Earlier releases: [release-to-2.0.1.md](release-to-2.0.1.md).

### 2.0.2 — 2026-11-19 — licence texts in every crate; the first release under the H37 review

The first release reviewed under the five-class standard (H37; owner's "option B", restarting 2.0.2
after the H35 rounds). Runtime behaviour unchanged. Fixed: no published crate had carried a licence
text or NOTICE (L1) — all three now ship `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE` and `third_party/`,
held equal to the root by `licence-copies.ts`. Release tooling: `bump.ts` restores the version files
when it fails (H1), every release subprocess has a time limit (H2), `release.ts` reads every page of
crates.io's list (B-h1); a README privacy statement (P3). CI only publishes; every gate is local.
The owner kept the release approval local — no GitHub environment (S1, the accepted risk:
`releasing.md` § Repository settings); rulesets on `main` and `v*` tags set.

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

- **Review:** `Review complete: f945956` (gitignored `review-issues.md`). First review: B1, H1, H2,
  L1, S1, P3 accepted (plus sibling notes); re-review 1: R-B1, R-S1; re-review 2: empty in all five
  classes. S1 then closed by the owner's decision (the workflow back to the reviewed bytes).
- **Platforms verified** (nightly `708c94ef0`, commit `76ca5a0`, 2026-11-19; no code changed after):
  - `win-x64`: gate 21 / 21 (workspace tests 608 / 0 / 1; v2.0.1's 70 / 0), S2 64,603 / 0 / 0 over
    288 (0 regressed), carry-forward vs v2.0.1 0 / 0 (patch), Miri 33 / 33.
  - `linux-x64`: gate 21 / 21 (607 / 0 / 1 — one test is `#[cfg(windows)]`; v2.0.1's 69 / 0), S2
    64,603 / 0 / 0, carry-forward 0 / 0, Miri PASSED.
- **Checklist:** floor PATCH (`bump.ts patch --dry-run`: surface 0 / 0, semver patch ×2, behaviour
  0 / 0, v2.0.1's tests 70 / 0). Size: CLI 845,824 B, DLL 536,064 B — byte-identical to v2.0.1 built
  the same way today (sha256 compared), so speed unchanged by construction; 2.0.1's recorded
  535,552 B DLL is not reproduced by 2.0.1 itself today. Both binaries import only Windows-provided
  DLLs; the CLI runs from an empty folder on a system-only `PATH`. ROADMAP has no 2.0.2 row
  (review-gate allows only release notes after the reviewed commit).
- **Trial of the changed `release.yml`:** `main` `80891c6`, run 44642273945 — `checks` green, the
  rest skipped (version 2.0.1).
- **The release run.** Owner: "release" (2026-11-19). `bump.ts patch` → `bump to v2.0.2`;
  `release.ts` refused twice before pushing — (1) `review-gate.ts` counted the bump's internal pin as
  unreviewed: fixed in `166e918`, the bump undone and remade (`b3fb838`), `Review complete:` moved
  `f945956` → `166e918` (only gate scripts changed); (2) `prev-tag-tests.ts`'s cleanup hit a
  transient Windows lock (`EBUSY`) after its tests ran (open issue I9) — retried unchanged; (3) green,
  `main` pushed = `b3fb838` (read back).
- **✅ PUBLISHED 2026-11-20 (UTC)**: run 44643955150, all four jobs success. Tag `v2.0.2` (annotated,
  CI's) peels to `b3fb838`. Release page `v2.0.2` by **`github-actions[bot]`**, not a draft, titled
  from the CHANGELOG heading. crates.io: wasmrt-core, wasmrt-capi, wasmrt at 2.0.2, not yanked,
  `MIT OR Apache-2.0` (API; created 00:13:07–00:13:12 UTC) — the first publish through trusted
  publishing from CI. The published `wasmrt-core-2.0.2.crate` holds `LICENSE-MIT`, `LICENSE-APACHE`,
  `NOTICE`, `third_party/LICENSES.md`, `third_party/wabt/LICENSE` (L1 reached users) and
  `.cargo_vcs_info.json` sha1 `b3fb838`. As a user (U10): `cargo install wasmrt --version 2.0.2` in a
  scratch root → `wasmrt 2.0.2 (abi 1)`, twice (2026-11-19 and 11-20). Step 9: `surface/released.txt`
  re-recorded from the tag (`9cd567c`), only its `released-as` line changed. The floor since is PATCH.
