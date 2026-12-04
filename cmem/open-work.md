# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-04. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02), W14 and W15 in 5.0.2 (2026-12-04); all moved to the archive.

- **Align — the 64-byte function alignment (W9's flag, `.cargo/config.toml`)**: since W14 (5.0.2) it buys no speed
  (align 0 / 16 / 64 within 1-5%); dropping it saves about 37 KB of the CLI. The owner's call; Linux not measured.
- **C63 — the descriptor slot's charge**: W15 charges 8 bytes an object for it; asked of wazmrt in letter C63
  (2026-12-04), open until wazmrt answers.

## To relay — wasmrt cannot write there

- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
