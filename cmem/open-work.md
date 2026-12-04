# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-02. Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02) and moved to the archive; the 5.0.0 reviews' notes shipped in 5.0.1.

- **W15 — GC objects stored at their declared widths (owner, 2026-12-04: "document as is then lets fix what is missing
  and finalize the documentation in the next release"):** `--max-gc-bytes` charges 8 bytes an object plus each
  field's declared width (the contract with wazmrt, letter H47), but wasmrt stores 32 bytes an object
  (`HeapObject`: owner, type index, a `Vec`) and every field or element in a 16-byte `Value` — an `i8` array takes
  about 16× what it is charged, an `i64` or reference field 2×. The review note 1 of 5.0.0. Documented as is
  (2026-12-04): `ResourceLimits::max_gc_bytes`, `wasmrt.h`, the README, `--help`. The fix: store each field at its
  declared width, so the charge is what is stored; the contract is unchanged. ⚠️ A reference does not fit the 8
  bytes charged today: it uses `HOST_TAG` (bit 64) and `EXTERN_TAG` (bit 65) above the low 64 bits; the design must
  pack them into 64 bits or charge differently (the latter is a contract row with wazmrt). Design first:
  [design-w15-gc-storage.md](design-w15-gc-storage.md). Then: the docs finalized in the release that ships it.

- **W14 — W9's follow-up (optional, not for any release yet):** with EVERY branch target aligned to 64 B, not only
  functions, the bench ran up to 12% faster (W9's measurement, archived); by compiler flag that costs +42% size. A
  dispatch whose hot targets do not depend on placement would take the gain without the size: a design question.
  Design (owner, 2026-12-04: "Design it"): [design-w14-dispatch.md](design-w14-dispatch.md) — recommends a small hot
  pre-match ahead of the big one (+11-18% on `sum` for +0.3% size, measured on a loaded machine: a quiet rerun first).

## To relay — wasmrt cannot write there

- **R2 — wasmtk:** about ten generated `tests/wasi/wasm_wasi_bundle/**/*.wat` modules `throw 0` with no tag
  declared (`dynrt_eval_bundle/main_*.wat`, `sharedheap_bundle/main_wasic.wat`): a generator defect that
  wasm-tools and wasmrt both refuse (found by `scripts/wat-corpus.ts`, 2026-10-24).
- **R3 — wazmrt (an observation, not a contract row):** `0edbc5c` built `-Doptimize=ReleaseSmall` from a
  scratch `git archive` (2026-10-27) failed wazmrt's size gate: `wazmrt.lib` 1,075,426 vs ceiling 1,075,310
  (+116). Cause unmeasured (a guess: a static library records object paths). Relay through the owner.
- **R4 — GitHub:** commit ids from wasmrt's two history rewrites stay retrievable until GitHub's garbage
  collection; a full purge is a support request (the owner's call).
