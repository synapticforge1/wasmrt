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

- **W14 — a dispatch whose hot targets do not depend on placement: BUILT 2026-12-04, ships in 5.0.2** (owner: "Do W14
  first, then release"): [design-w14-dispatch.md](design-w14-dispatch.md) option B. Left: whether to drop the 64-byte
  function alignment (W9's flag), which W14 makes unnecessary for speed (−37 KB CLI) — the owner's call; Linux
  numbers not measured. Moves to the archive when 5.0.2 is released.

## To relay — wasmrt cannot write there

- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
