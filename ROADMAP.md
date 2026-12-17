# wasmrt roadmap

**wasmrt** is a fast, small, idiomatic-**Rust** WebAssembly runtime — a from-scratch port of the
battle-tested Zig runtime [`wazmrt`](https://github.com/synapticforge1/wazmrt). **That oracle relationship is
retired** (see the anchor change below) — wasmrt is finished on its own terms, measured against the
official spec testsuite, wasmtime's observable behaviour, and the wasmtk WASI corpus.

This page tracks that journey. It updates on **every release**, so you can follow exactly what works
today — not what's promised.

## How versions map to progress

The version number measures **what genuinely runs and passes its gate** — never inflated to signal
maturity:

- **`0.x`** — in progress. Each release lands a gated stage; the number reflects what actually runs and
  is verified against the official spec testsuite.
- **`1.0.0`** — **the conformance clear-out**: the official spec testsuite driven to **zero failures,
  zero skips and zero unrun files**, with an empty baseline and no deliberate spec deviations. Every
  in-scope proposal is already implemented (tail calls landed 2026-08-14), so what remains is the
  residual itself — the proposals the corpus contains that wasmrt had not targeted, and the blocks that
  never ran at all.
- **After `1.0.0`** — the next release is **`2.0.0`** (a validation correction that refuses a module
  `1.0.0` accepted, which the bump gate counts as major), then the four review phases, in a deliberate
  order, each numbered by the bump gate: hardening, bug hunt + code hygiene, optimization review,
  security review. The last two are **review-and-recommend**: they produce costed findings for a
  decision, not a unilateral pass.

Nothing is marked ✅ here until it passes its conformance gate — a checkmark means *verified against the
official spec testsuite*, not merely "coded."

> **Anchor change (owner, 2026-08-11).** Through T9, wasmrt was gated against the `wazmrt` Zig runtime as
> a frozen oracle. **That is retired.** The two runtimes are now independent entrants competing for
> inclusion in **wasmtk** and the **universalWasmLoader-\*** runtimes, decided on the smallest and fastest
> binary; **rsxtk takes wasmrt by default** through the native Rust interface. Correctness anchors on the
> external references that were always the harder test — the official spec testsuite, wasmtime's
> observable behaviour, and the wasmtk WASI corpus.

Legend: ✅ done & verified · 🚧 in progress · ⬜ planned

## Stage ladder

| Version | Stage | Delivers | Status |
| --- | --- | --- | --- |
| **0.1.0** | Scaffold | 3-crate workspace builds on all four surfaces (CLI, static lib, cdylib, freestanding `wasm32`) | ✅ |
| **0.2.0** | Types + reader | value/reference types, spec-correct LEB128 decode | ✅ |
| **0.3.0** | Opcode IR | the shared pre-decoded instruction table | ✅ |
| **0.4.0** | Decode | full module decoding | ✅ |
| **0.5.0** | Validate (core) | the spec type-checker over the core language | ✅ |
| **0.6.x** | Interpret | execution, one feature slice at a time — compute, memory, tables/reftypes, WasmGC, SIMD, multi-memory, threads/atomics, memory64, exception handling | ✅ |
| **0.7.0** | Text toolchain + Validate (complete) | `.wat` assembler + `.wast` runner, bringing the official spec testsuite online; plus the SIMD / atomics / GC / EH typing arms, so the type-checker covers everything the interpreter runs | ✅ |
| **0.8.0** | WASI + CLI | host imports + module linking on a shared store + WASI preview 1 **including the sandboxed filesystem** (`--dir` / `--ro-dir` preopens); plus `#![forbid(unsafe_code)]` in the engine | ✅ |
| **0.9.0** | C ABI | the `wasmrt.h` embedding surface — checked handles, caller-based host callbacks, configurable proposals + resource ceilings; gated by c-smoke, link-completeness and Miri | ✅ |
| **1.0.0** | **Conformance clear-out** | the spec testsuite to **zero failures / zero skips / zero unrun**, empty baseline, zero deliberate deviations — which brings the proposals the corpus contains into scope. Met: **64,603 / 0 / 0 over 288 files**. Also ships tail calls, module pinning (`wasmrt pin`), the iteration bound, wazmrt's CLI shape and binaryang D2's `--features` | ✅ |
| **2.0.0** | Type-rule correction | an `exact` reference type needs reference-types (binaryang D2 2.2.0, wasm-tools); wasmrt held to D2's type and encoding rules in `cargo test` | ✅ |
| **2.0.1** | Release tooling | the GitHub Release page made through the REST API, not the GitHub CLI; no code changes | ✅ |
| **2.0.2** | Licence texts + the five-class review | every published crate carries its licence texts and notices; the first release reviewed in five classes and published by CI | ✅ |
| **3.0.0** | wasmtime's refusals, one-pass load, efficiency | the wasmtime implementation limits measured as needed; refusals in wasmtime's words and almost always at its offset; decode and validation in one pass; function calls ~3× faster and a large module's memory a third to two thirds lower; safe CLI file writes and the pin DB's OS lock; the C ABI store guard; MSRV 1.100 | ✅ |
| **4.0.0** | Leaner memory, faster start | functions decoded on their first call, a 32-byte decoded instruction (was 64), function types looked up once (validation no longer quadratic in imports × calls), element segments without copies, built for speed as well as size; refusals at wasmtime's offset for every module-level check; the CLI built for WASI writes files | ✅ |
| **4.1.0** | stdin and summed ceilings | a WASI guest reads the process's stdin on demand (`WasiCtx::inherit_stdin`, on in `wasmrt wasi`, and in the C ABI); `memory.grow` / `table.grow` count all of an instance's memories / tables against the ceiling | ✅ |
| **5.0.0** | One budget, wasmtime's limits, wasm-tools' type refusals | memories and tables share one byte budget; a GC ceiling in bytes (`--max-gc-bytes`; no collector, by decision); more than 100 memories or a subtype chain deeper than 63 refused at decode; a rec group's type rules refused at decode in wasm-tools' words, offset and order; 64-byte function alignment (faster, and steady across code changes) | ✅ |
| **5.0.1** | The 5.0.0 review's notes | a type index past 1,048,575 refused where it is read, in wasm-tools' words; a `Module` built in code (or from `.wat`) held to the 100-memory and depth-63 limits; API docs built with warnings as errors; the licence ledger names `canonical.rs` and the two limit values | ✅ |
| **5.0.2** | GC storage at declared widths, a faster interpreter | GC fields and elements stored at their declared widths, so `--max-gc-bytes` counts what they hold; the hot operations dispatched by a first match (14–25% faster, steady across code placement); "unknown type" at wasm-tools' offset and in its words; no build-machine path in the binaries | ✅ |
| **5.0.3** | Smaller builds | the 64-byte function alignment dropped (no speed lost after 5.0.2's dispatch; CLI −38 KB, DLL −28 KB on win-x64) | ✅ |
| **5.1.0** | A faster interpreter, `--preload`, output failures | hot loops 14–35% faster (opt-level 3, loads and stores in the hot dispatch, superinstructions); `--preload NAME=PATH` links a module's exports into another (`Instance::from_store`); a write that fails fails the run (a closed stream on Windows, a lost reader, a full disk; on unix a stream closed before start is `/dev/null`, as documented); a `proc_exit` status outside 0 to 125 is an error, as in wasmtime; a directory fd cannot be re-pointed out of its preopen; frames and host allocations bounded | ✅ |
| **5.1.1** | A checked release script | no crate change; the release script compares its package list with the workspace (`cargo metadata`), so a new or un-bumped package is refused by name | ✅ |
| **5.1.2** | Guest-driven host allocations bounded | a table, a call frame or a GC array the host cannot allocate is refused with a named error, not an abort; file and stdio iovecs move through one 64 KiB buffer (16 M one-byte iovecs: 44 s to 0.35 s); a guest path over 128 KiB is `NAMETOOLONG` | ✅ |

## What you can do with wasmrt (use-case matrix)

Checked off as each capability lands and passes its gate.

### Run WebAssembly
| Use case | Status | Lands in |
| --- | --- | --- |
| Decode a `.wasm` module | ✅ | 0.4 |
| Validate a module (reject malformed/invalid) | ✅ | 0.5 |
| Run a pure-compute export (e.g. `fib`, `factorial`) | ✅ | 0.6 |
| Linear memory + globals | ✅ | 0.6 |
| `call_indirect`, multi-table, reference types | ✅ | 0.6 |
| Bulk memory/table ops | ✅ | 0.6 |
| WasmGC (structs/arrays/i31, casts) | ✅ | 0.6 |
| SIMD (full `v128`, incl. relaxed) | ✅ | 0.6 |
| Multi-memory | ✅ | 0.6 |
| Threads / atomics | ✅ | 0.6 |
| memory64 | ✅ | 0.6 |
| Exception handling (exnref + legacy) | ✅ | 0.6 |
| Type-check every construct above | ✅ | 0.7 |
| Host imports (link a module against another) | ✅ | 0.8 |
| Restrict which proposals a guest may use | ✅ | 0.9 |
| Configurable resource ceilings (memory, call depth, GC) | ✅ | 0.9 |
| Tail calls (`return_call`/`return_call_indirect`/`return_call_ref`) | ✅ | 1.0.0 |

### Text & conformance
| Use case | Status | Lands in |
| --- | --- | --- |
| Assemble `.wat` → `.wasm` | ✅ | 0.7 |
| Run `.wast` spec scripts | ✅ | 0.7 |
| Pass the official WebAssembly spec testsuite | ✅ **64,603 / 0 / 0 over 288 files**: zero failed, skipped or unrun (measured 2026-10-24) | 0.7 → 1.0.0 |

### WASI & the CLI
| Use case | Status | Lands in |
| --- | --- | --- |
| Run a WASI preview-1 program (stdout/args/env/clock) | ✅ | 0.8 |
| Sandboxed filesystem (`--dir` / `--ro-dir` preopens) | ✅ | 0.8 |
| Module pin verification (a SHA-256 allow-list, `wasmrt pin`) | ✅ | 1.0.0 |
| Module signatures | ⬜ | — |

### Embed wasmrt
| Use case | Status | Lands in |
| --- | --- | --- |
| Native shared library via the C ABI (`wasmrt.h`) | ✅ | 0.9 |
| Embed wasmrt itself inside another `wasm32` host | ⬜ | loader Phase 4 |
| Rust embedding via the `wasmrt-core` crate | ✅ | 0.9 |

## Follow along

- **crates.io:** [`wasmrt`](https://crates.io/crates/wasmrt) (CLI) · `wasmrt-core` (library) · `wasmrt-capi` (C ABI)
- **Releases & tags:** each stage ships a `vX.Y.Z` GitHub release with notes.
- **Changelog:** [CHANGELOG.md](CHANGELOG.md).

Scope note: wasmrt targets **full wasmtime browser-standard parity + memory64**, with **WASI preview 1**.
WASI preview 2/3 and the component model are out of scope.
