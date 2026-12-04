# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-02. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02) and moved to the archive; the 5.0.0 reviews' notes shipped in 5.0.1.

- **W15 — GC objects stored at their declared widths: BUILT 2026-12-04, ships in 5.0.2** (owner: "approved",
  design § 11): `HeapObject` holds its fields' bytes (`data: Box<[u8]>`, 24 B a record); a reference is 8 bytes
  (null all ones; `any`/`extern` told apart by the top two bits, extern internalized; a host address past 2^62 in
  `Pools::wide_hosts`); func/exn verbatim. Docs finalized (Rust doc, `wasmrt.h`, README, `--help`, CHANGELOG,
  security-model.md). Left: the descriptor slot's charge, asked of wazmrt in letter C63; this entry moves to the
  archive when 5.0.2 is released.

- **W14 — W9's follow-up (optional, not for any release yet):** with EVERY branch target aligned to 64 B, not only
  functions, the bench ran up to 12% faster (W9's measurement, archived); by compiler flag that costs +42% size. A
  dispatch whose hot targets do not depend on placement would take the gain without the size: a design question.
  Design (owner, 2026-12-04: "Design it"): [design-w14-dispatch.md](design-w14-dispatch.md) — recommends a small hot
  pre-match ahead of the big one (+11-18% on `sum` for +0.3% size, measured on a loaded machine: a quiet rerun first).

## To relay — wasmrt cannot write there

- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
