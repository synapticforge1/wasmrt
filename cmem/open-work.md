# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-04. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02), W14 and W15 in 5.0.2 (2026-12-04); all moved to the archive.

- **Align — drop the 64-byte function alignment: DONE 2026-12-04, unreleased** (owner: "Drop it"): flag removed
  from the three x86-64 tables of `.cargo/config.toml`; measured level on win-x64, level or faster on linux-x64; CLI
  −38 KB. Ships in the next release; moves to the archive then.
- **C63 — the descriptor slot's charge**: W15 charges 8 bytes an object for it; asked of wazmrt in letter C63
  (2026-12-04), open until wazmrt answers.

## To relay — wasmrt cannot write there

- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
