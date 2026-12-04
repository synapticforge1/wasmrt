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

- **Notes — the below-floor review notes** (owner, 2026-12-04: "we will need to fix the 'below the floor' items"): I2-I8
  and I10 (review-issues.md, gitignored) and N1 (5.0.3 hardening: the gate's RUSTFLAGS warning does not name gnullvm's
  `+crt-static`). Proposed to the owner, waiting for "go": fix I5 (architecture.md's wasm32 artifact claim), I6 (stale
  counts), I10 (CLI tests' temp folders), N1; re-measure I3 then close or fix; I8 with `ErrorKind::DirectoryNotEmpty`
  (no Mac to test); read I2 and I7 first; I4 stays open until binaryang's D1 changes.

## To relay — wasmrt cannot write there

- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection. Checked 2026-12-04 (owner: "Fix item 5"): still served (HTTP 200), with 0 forks and no pull refs, so only
  GitHub Support can purge them. The request, with the 358 old ids and the re-check, is written for the owner to file:
  `local/r4-github-support-request.md` (gitignored). Open until the old ids give 404.
