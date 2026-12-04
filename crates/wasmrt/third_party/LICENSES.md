# Third-Party Licenses & Attribution

wasmrt is licensed **`MIT OR Apache-2.0`**. That covers *our own* original code.
Any code we incorporate or adapt from another project stays under **its own
original license**, and every such use is recorded in the [Component
Ledger](#component-ledger) below. This file is the single source of truth for
license compliance. (Mirrors the source project `wazmrt`'s compliance scaffold.)

> **Rule of thumb:** you may *look at* any project freely. Before you *copy or
> adapt* even a few lines, complete the [Adoption Checklist](#adoption-checklist)
> and add a ledger entry. "I reimplemented the idea from scratch without looking
> at their code" is fine and needs no entry; "I ported their function" always
> needs one.
>
> **wasmrt status:** the engine is 100% original Rust. The port of `wazmrt` is
> the owner's own code (not a third-party adoption). **Two components are
> recorded**: the instruction-table DATA vendored for the shared-definitions
> cross-check, which binaryang derived from WebAssembly/wabt (2026-10-23), and
> wasmtime's implementation-limit VALUES, from wasmparser (2026-11-24).
> 🔁 Since 2026-10-24 part of it SHIPS (owner: shipping is cleared, with this
> attribution, until binaryang's rewrite addresses it): the generated
> `tables.rs`. wasmrt still ships its **own**
> `wasmrt.h` and does **not** vendor the standard wasm-c-api `wasm.h` (unlike
> wazmrt).

---

## License obligations at a glance

All reference projects are **permissive** (no copyleft). Compatibility is
one-way: MIT/ISC code can flow into an Apache-2.0-governed distribution, but
Apache-2.0 code cannot be relabeled as MIT. Because wasmrt is dual `MIT OR
Apache-2.0`, incorporated Apache-2.0 code keeps its Apache terms for those files
— a downstream user who chooses "MIT" for wasmrt still complies with Apache-2.0
for the incorporated portions. That is normal and expected.

| License | To reuse code you MUST | Patent grant | Notes |
|---|---|---|---|
| **MIT** | Preserve the copyright + permission notice in source; reproduce it in binary distributions' docs. | No | Simplest. |
| **ISC** | Same as MIT (functionally identical, shorter). | No | Treat like MIT. |
| **Apache-2.0** | Preserve notices; include the license; **propagate the NOTICE file**; **mark your changes** in modified files (§4). | **Yes** (§3) | Heaviest obligations. |
| **Apache-2.0 WITH LLVM-exception** | Same as Apache-2.0, **except** the attribution requirement is waived for portions embedded into compiled/object output. | Yes | Strictly more permissive than plain Apache-2.0. |

**Practical rules for this repo:**
1. Copy the upstream `LICENSE` file into `third_party/<component>/LICENSE`.
2. If the upstream ships a `NOTICE` file (Apache projects), copy it too, and
   ensure our top-level `NOTICE` references it.
3. In any source file where we adapt Apache-2.0 code, add a header change-note:
   `// Adapted from <project> (<SPDX>); modified by wasmrt — see third_party/LICENSES.md`.
4. Keep an SPDX tag at the top of files that contain third-party code, e.g.
   `// SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception`.

---

## Adoption Checklist

Run this **before** incorporating code from any project. It satisfies both the
project's evaluation goal (is it worth it?) and the compliance goal (are we
allowed, and did we document it?).

- [ ] **Benefit vs. drawback** documented: what it buys us (speed, binary size,
      correctness) vs. cost (complexity, deps, maintenance, portability to wasm).
- [ ] **License identified** and confirmed against the upstream `LICENSE` file
      (not just the README badge — see wasmtime, whose badge omits the LLVM
      exception).
- [ ] **Compatible** with `MIT OR Apache-2.0` distribution (all reference
      projects are; re-verify for anything new).
- [ ] Upstream `LICENSE`/`NOTICE` copied into `third_party/<component>/`.
- [ ] **Ledger entry added** below with source, commit/version, files, and the
      obligation actions taken.
- [ ] Change-notes + SPDX headers added to the adapting source files.
- [ ] `NOTICE` updated if an Apache-2.0 component was added.

---

## Component Ledger

Newest first. Copy the template below for each future adopted component.

### bytecodealliance/wasm-tools `wasmparser` — implementation-limit values and error wording (2026-11-24)
- **Source:** https://github.com/bytecodealliance/wasm-tools/tree/main/crates/wasmparser
- **Version / commit:** crate `wasmparser` 0.263.0 (crates.io): `src/limits.rs`; the error sentences of
  its decoder (`src/binary_reader.rs`, `src/readers/`) and validator (`src/validator/operators.rs`,
  `src/validator/core.rs`, and — 🆕 2026-12-02, wasmrt 5.0.0 — `src/validator/core/canonical.rs`: the rec-group
  sentences and their order); `RefType::wat` (`src/readers/core/types.rs`).
- **License (SPDX):** `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` (the crate's `license` field,
  confirmed against its licence files); **used under MIT**. Copyright notice retained: *Copyright 2017
  Mozilla Foundation* (the header of `limits.rs`). So `limits.rs` is `SPDX-License-Identifier: MIT`, not
  wasmrt's `MIT OR Apache-2.0`: whichever licence a user takes wasmrt under, this data stays under MIT.
- **License file:** `third_party/wasmparser/LICENSE-MIT` (verbatim). The crate ships no `NOTICE` file.
- **What we reused:** DATA, not code: the limit values (the counts, sizes and depths wasmtime refuses
  past), their order, and the error wording wasmparser reports for them; the sentences it reports a
  malformed or invalid module in (`type mismatch: expected i32 but nothing on stack`, `unknown table 3:
  table index out of bounds`, …), the names it gives types in them (`RefType::wat`), and the order of a
  few checks (a memarg's alignment before its memory; `table.copy`'s source before its destination; 🆕 a rec
  group's type rules — `sub type cannot have a final super type`, `descriptor with no matching describes`, … —
  and the order `canonical.rs` asks them in, wasmrt 5.0.0). 🆕 Two more limit values (wasmrt 5.0.0, letter C62,
  2026-12-01): `MAX_WASM_MEMORIES` (100) and `MAX_WASM_SUBTYPING_DEPTH` (63), with their sentences.
- **Where it lives in wasmrt:** `crates/wasmrt-core/src/limits.rs` (compiled into every binary); the
  sentences in `validate.rs`, `types.rs` (`DecodeError`'s Display, `ValType::wat_name`), `module.rs`,
  `opcode.rs` and `reader.rs`. The checks that use them are wasmrt's own.
- **Modifications:** renamed without the `MAX_WASM_` prefix, given wasmrt's types, and a measured subset
  kept (owner, 2026-11-24). The file's header says so.
- **Obligations satisfied:** [x] license copied  [x] NOTICE (none upstream; attribution in ours)
  [x] change-note in the source  [x] SPDX header in the source
- **Benefit / drawback note:** the owner's decision (2026-11-23) to refuse exactly what wasmtime refuses,
  at the same offsets; a module wasmtime rejects for size is no longer accepted by wasmrt. Review L1
  (2026-11-24) found the table transcribed without this entry.

### WebAssembly/wabt — instruction-table data, via binaryang's shared definitions (2026-10-23)
- **Source:** https://github.com/WebAssembly/wabt, by way of the owner's own
  https://github.com/synapticforge1/binaryang (`src/definitions/*.json`). binaryang
  populated its D1 instruction table from its wabt-ts port's opcode table.
- **Version / commit:** binaryang `v4.2.0` (commit `3d7046355db6136743cf25af32455d865a2423cd`), as
  `definitions/binaryang/PIN.json` pins it (re-pinned 2026-12-04 from `v2.2.0`; the three data files are
  byte-identical, only the label moved). 🔁 2026-11-30 (release review B2): this line said `v1.14.0`
  (commit `7ebcee3ad055`), the first pin; the pin moved to `v2.2.0` and this line was not updated.
  The license text was taken from wabt tag `1.0.41` (commit
  `03a00a1334e6121fb0cce4fccbd6bb109b68acaa`). Which wabt revision binaryang's port is based on is
  recorded in binaryang, not here.
- **License (SPDX):** `Apache-2.0` (wabt's portion). binaryang's own additions are MIT (same owner).
  Copyright notice retained: *Copyright 2016 WebAssembly Community Group participants*.
- **License file:** `third_party/wabt/LICENSE`. wabt ships **no** `NOTICE` file (checked
  2026-10-23: none at the repo root), so there is no NOTICE to propagate; the top-level `NOTICE`
  carries the attribution instead.
- **What we reused:** DATA, not code: the instruction table (mnemonic, encoding, immediate kinds,
  stack signature, gating feature) and binaryang's feature and verdict lists.
- **Where it lives in wasmrt:** `definitions/binaryang/{opcodes,features,verdicts}.json` (vendored,
  unmodified, verified by hash), and two files GENERATED from them by `scripts/definitions.ts`:
  `crates/wasmrt-core/src/definitions.rs` (`#[cfg(test)]`, for the cross-check) and, 🆕 since
  2026-10-24, `crates/wasmrt-core/src/tables.rs`, which is **compiled into every binary**: the
  exhaustive opcode → proposal map, the relaxed-SIMD set, and the `0xFD`/`0xFE` mnemonic tables.
- **Modifications:** the JSON is verbatim. Both generated files re-express it as Rust (a mechanical
  transformation, keyed on wasmrt's own `Op` variants in `tables.rs`, with one reasoned override),
  and each file's header says so.
- **Obligations satisfied:** [x] license copied  [x] NOTICE (none upstream; attribution in ours)
  [x] change-note in the generated source  [x] SPDX header in the generated source
- **Benefit / drawback note:** it lets a test hold wasmrt's own opcode and feature tables to the
  workspace's single source (letter H10). It found a real gating defect on its first run. Since
  2026-10-24 it also replaces the hand-kept tables (H10 step 2), measured at +1,024 bytes on the
  release CLI and −512 bytes on the cdylib.

<!--
### <component-name>
- **Source:** https://github.com/<org>/<repo>
- **Version / commit:** <tag or 40-char SHA — pin it>
- **License (SPDX):** <e.g. Apache-2.0 WITH LLVM-exception>
- **License file:** third_party/<component>/LICENSE
- **What we reused:** <specific functions/files/algorithm>
- **Where it lives in wasmrt:** <path(s)>
- **Modifications:** <summary of changes, or "verbatim">
- **Obligations satisfied:** [x] license copied  [x] NOTICE propagated (if Apache)
  [x] change-notes in source  [x] SPDX headers
- **Benefit / drawback note:** <one line on why it earned its place>
-->

> **Note on `wasm.h`:** the source project wazmrt vendored the standard
> wasm-c-api `wasm.h` (Apache-2.0) because its integration ABI *was* the
> wasm-c-api. wasmrt deliberately ships its **own** `wasmrt.h` instead (see
> `cmem/loaders.md`), so it vendors nothing and has no such ledger entry.

---

## Reference project inventory

Evaluation candidates (same set as wazmrt). Status is **Evaluating** — code is
adopted only after an Adoption Checklist + Component Ledger entry above.
Verified against each upstream `LICENSE` file (per wazmrt, 2026-07-02).
**wasmtime is additionally the feature-parity target** ("run what wasmtime runs";
see `cmem/vision.md`) and the runtime wasmrt replaces under the loaders — that is
a behavioral goal, not a code adoption.

| Project | License (SPDX) | Status |
|---|---|---|
| [wasm-micro-runtime (WAMR)](https://github.com/bytecodealliance/wasm-micro-runtime) | `Apache-2.0 WITH LLVM-exception` | Evaluating (size benchmark) |
| [wasm3](https://github.com/wasm3/wasm3) | `MIT` | Evaluating (size benchmark) |
| [wasmtime](https://github.com/bytecodealliance/wasmtime) | `Apache-2.0 WITH LLVM-exception` | Evaluating (feature-parity target; being replaced under the loaders) |
| [wasmer](https://github.com/wasmerio/wasmer) | `MIT` | Evaluating |
| [wai](https://github.com/k-nasa/wai) | `MIT` | Evaluating |
| [wasmi](https://github.com/wasmi-labs/wasmi) | `Apache-2.0 OR MIT` | Evaluating |
| [rust-wasm](https://github.com/yblein/rust-wasm) | `ISC` | Evaluating |
| [wain](https://github.com/rhysd/wain) | `MIT` | Evaluating |
| [wazero](https://github.com/tetratelabs/wazero) | `Apache-2.0` | Evaluating |
| [wasm-c-api](https://github.com/WebAssembly/wasm-c-api) (the C API standard) | `Apache-2.0` | Not adopted — wasmrt ships its own `wasmrt.h` |

> **Trademarks:** permissive licenses grant no trademark rights. Do not use the
> "Wasmtime", "Wasmer", "wazero", etc. names to brand wasmrt or imply
> endorsement — attribution in this file is not branding.
