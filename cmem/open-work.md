# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-04. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02), W14 and W15 in 5.0.2, Align in 5.0.3 (2026-12-04); all moved to the archive.

- **C64 — the contract's pen** (owner, 2026-12-04): wazmrt agreed (steps 1-4; v47 final, nothing in progress).
  Next: mirror v47 byte-for-byte and measure it; write v48 (record-only: "wasmrt LEADS", the cadence table swapped).
  wazmrt's four findings to measure on wasmrt's CLI: (a) a WASI command's start function runs before `_start` and a
  `proc_exit` there ends the run; (b) `proc_exit(256)` exits 0; (c) output to an inherited handle is written at the
  file's position; (d) stderr writes succeed when stdout is dead.

- **Notes — the below-floor review notes: DONE 2026-12-04, unreleased** (owner: "lets do the below floor items"):
  I2, I5-I8, I10 were fixed in `b560f42` (2026-11-23) and are now closed; I3 re-measured and closed; N1 fixed; N2 (new:
  failed script runs left temp folders) fixed in `c-gate.ts`, `behaviour-corpus.ts`, `differential-fuzz.ts`. I4 stays
  open, by design (binaryang D1). Ships in the next release.
- **Printer — Wasm to WAT** (owner asked 2026-12-04): wasmrt has none (`loaders.md`: wasmprinter has no counterpart).
  Not requested yet; a MINOR if built.
- **C65 / W16 — interpreter speed** (owner, 2026-12-04: "figure out where the extra slow down occurs, then
  recommend"; then "I want all items that increase the speed"): [design-w16-interpreter-speed.md](design-w16-interpreter-speed.md).
  Items 1-5 built and measured (§5), unreleased: `sum` −26%, load/store −35%, sort + map −31% vs 5.0.3; CLI +16.7%.
  Next: item 6, the register machine, as a design for the owner. C65 answered.
- **C66 — rsxtk's S1 and H1** (owner, 2026-12-04: "review and fix the found items"): both fixed with tests that
  fail on 5.0.3; `security-model.md` corrected. Answered; rsxtk closes the letter once it verifies the release.

## To relay — wasmrt cannot write there

- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection. Checked 2026-12-04 (owner: "Fix item 5"): still served (HTTP 200), with 0 forks and no pull refs, so only
  GitHub Support can purge them. The request, with the 358 old ids and the re-check, is written for the owner to file:
  `local/r4-github-support-request.md` (gitignored). Open until the old ids give 404.
