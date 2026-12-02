# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-02. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

Nothing open for the next release: W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02) and moved to the archive.

- **W14 — W9's follow-up (optional, not for any release yet):** with EVERY branch target aligned to 64 B, not only
  functions, the bench ran up to 12% faster (W9's measurement, archived); by compiler flag that costs +42% size. A
  dispatch whose hot targets do not depend on placement would take the gain without the size: a design question.

## To relay — wasmrt cannot write there

- **R2 — wasmtk:** about ten generated `tests/wasi/wasm_wasi_bundle/**/*.wat` modules `throw 0` with no tag
  declared (`dynrt_eval_bundle/main_*.wat`, `sharedheap_bundle/main_wasic.wat`): a generator defect that
  wasm-tools and wasmrt both refuse (found by `scripts/wat-corpus.ts`, 2026-10-24).
- **R3 — wazmrt (an observation, not a contract row):** `0edbc5c` built `-Doptimize=ReleaseSmall` from a
  scratch `git archive` (2026-10-27) failed wazmrt's size gate: `wazmrt.lib` 1,075,426 vs ceiling 1,075,310
  (+116). Cause unmeasured (a guess: a static library records object paths). Relay through the owner.
- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
