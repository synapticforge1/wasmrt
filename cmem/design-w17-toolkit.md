# W17 design — a Rust toolkit aligned with binaryang: wat→wasm, wasm→wat, the optimizer

Status: SCOPED, 2026-12-04; nothing built. binaryang answered C67 the same day: all agreed; it merges
`fix/defects-gaps`, releases, writes the section specification, and sends the tag to pin (P1 waits on it). Owner decided: a Rust port (after §4b: "That seems to answer the
question"); the assembler writes binaryang's bytes exactly; the optimizer is phased by -O level. Coordination with
binaryang: letter C67. Owner: "route B" (a Rust printer), then "can we
align the wat->wasm, wasm->wat, and the optimizer with binaryang as built but in rust instead of typescript?"

## 1. What it changes

`vision.md` (owner, 2026-08-11) put printing and rewriting modules out of wasmrt's scope: "toolkit functions … not
wasmrt scope". This brings them in, so that decision is superseded by the owner's words above. The binary-size contest
(`vision.md`) still stands, so where the toolkit lives (§4, decision 1) matters more than any other choice here.

## 2. What binaryang has (measured at binaryang `v4.2.0-20-g12a91d4a0`)

| part | TypeScript | lines | upstream it ports |
| --- | --- | ---: | --- |
| assembler (`wat2wasm`) | `src/parser/` | 9,976 | wabt (Apache-2.0) |
| printer (`wasm2wat`) | `src/writer/wat-writer.ts` + `tools/wasm2wat.ts` | 3,211 + 330 | wabt |
| optimizer (`wasm-opt`) | `src/passes/` (39 files) | 16,212 | binaryen (Apache-2.0) |
| the optimizer's IR | `src/ir/` | 17,405 | binaryen |
| reader, validator | `src/reader/`, `src/validator/` | 4,222, 6,483 | wabt |

wasmrt already has its own reader, validator and assembler (`wat.rs`, 7,779 lines). A line-by-line port does not fit:
binaryang's code works over its own module IR, and wasmrt's over its own decoded form. "Aligned" therefore means the
same OUTPUT, proven by running both on the same inputs (the contract's rule: measure by running, never by reading).

## 3. Measured: how far apart the assemblers are today

32 files sampled from wasmtk's 624-file `.wat` corpus (every 20th), each assembled by binaryang, wasmrt and wasm-tools:

- 27 assembled on all three. **Every one differs from binaryang's bytes, and every one is identical once custom
  sections are stripped** (`wasm-tools strip --all`): the code is the same.
- The differences are two custom sections. binaryang writes `binaryang.text-form`, which records how each instruction
  was written (bare or folded), so its `wasm2wat` prints it back the same way. Its `name` section differs too.
- 5 failed on binaryang only (wasmrt and wasm-tools accept them). The cause is FEATURE DEFAULTS, not defects:
  binaryang keeps wabt's defaults (`tag not allowed: enable the exceptions feature`), and wasmrt and wasm-tools turn
  on every proposal.
- Re-run with binaryang's `--enable-all` (it has the flag): **32 of 32 assemble, and all 32 are code-identical** to
  wasmrt's. The custom sections are the whole gap.

The printer and the optimizer have no wasmrt counterpart to compare yet.

## 3a. Measured: does the smallest optimized module run fastest on wasmrt? (owner's question, 2026-12-04)

binaryang `wasm-opt` at each level, run on wasmrt `b721dd5`+H2 (wall clock, median of 7; outputs identical):

| module | input | smallest (-Oz) | time at -O2 / -O3 / -Os / -Oz |
| --- | ---: | ---: | --- |
| `fib` (rustc) | 69,023 B | 43,352 B (−37%) | −5.6 / −4.3 / −4.6 / −5.1% |
| `work` (rustc) | 100,800 B | 67,592 B (−33%) | +0.1 / −0.4 / −0.4 / +0.4% |
| `sum` (hand `.wat`) | 110 B | 69 B | -O3 +38.7%, -Oz +38.3% |
| `mem` (hand `.wat`) | 188 B | 135 B | -O3 +5.5%, -Oz +7.8% |

Not by itself. LLVM already optimized the rustc modules' hot code; the bytes saved are mostly dead code, which costs
load time only (`fib` −5%). The hand loops got SLOWER: binaryen rewrites `loop { br_if exit; body; br top }` as
`loop { if cond { body; br top } }`, and W16's fused compare-and-branch matches `br_if` only. That is an interpreter
gap (fuse `local.get`×2, compare, `if` the same way), so wasmrt should run binaryen-shaped code as fast as its input
before any optimizer is made the default.

**Folded or linear does not change speed** (owner asked, 2026-12-04, expecting linear to be faster). Folding is
text syntax only: `(op a b)` is `a b op`. `work-Oz` and `sum-Oz` printed by binaryang with `--fold` and with
`--linear`, then reassembled: the code sections are identical. Only the `binaryang.text-form` section differs, which
a runtime skips. Run time, median of 7: `sum` 1,387 vs 1,399 ms, `work` 390 vs 403 ms (noise).

## 3b. Measured: binaryang compiled as one program (`bun build --compile`, bun 1.4.5)

The executable is 117 MB, and starts in 256 ms. On `work.wasm` (101 KB): `wasm2wat` 537 ms, `wat2wasm` 790 ms,
`wasm-opt -O2` 2,254 ms (`wasm-tools print`, for scale: 558 ms through the same shell).

## 4. Decisions (owner, 2026-12-04)

1. **A Rust port, not binaryang compiled with bun.** For bun (§3b): no port, aligned by construction. Against: Rust
   cannot call it (not `wasmrt-core`, the C ABI or rsxtk), it ships outside crates.io, it starts in 256 ms. Owner,
   after §4b: "That seems to answer the question then."
   Placement (recommended; confirm at P2): a new crate `wasmrt-tools`, a library plus its own CLI binary
   (`wasmrt-tools wat2wasm|wasm2wat|wasm-opt`). The `wasmrt` CLI, the C ABI library and `wasmrt-core` keep their
   size; rsxtk takes the library only if it asks for it. It lives in `crates/wasmrt-tools/`, a workspace member
   on the shared version, and depends on `wasmrt-core` (reader, validator, `wat.rs`), never the reverse. A release
   then publishes four crates: `release.ts`, release.yml and the read-back learn the fourth. Its `NOTICE` carries
   binaryen's attribution, so the other three crates do not.
2. **The assembler writes binaryang's bytes exactly**, the `binaryang.text-form` and `name` sections included.
   Every `.wat` pin moves (`interop.md` §3.1): a contract version, which wazmrt mirrors and builds.
3. **The optimizer is phased by -O level**, following binaryang's pipeline (`src/passes/pass.ts`,
   `getDefaultOptimizationPasses`) at the pinned binaryang tag.

## 4b. Estimated size (from line counts; nothing built)

The CLI is 1,229,824 B for about 35,000 shipped lines: 30-40 B a line. Printer (3,500 TS lines) 100-150 KB; the
assembler's two sections 20-50 KB; the optimizer (passes and IR, 33,600 lines) 1.0-1.5 MB, -O1 alone about a third.

## 5. The scope: what wasmrt adds, by phase

Each phase ends when its gate is green. The reference is binaryang at ONE pinned tag (§6); the corpus is wasmtk's
624 `.wat` files plus the spec testsuite's modules (both read-only, by path).

- **P0, interpreter** (`wasmrt-core` only): the `if`-shaped loop fused as `br_if` is (§3a). Gate: `sum-Oz` no slower
  than `sum`; no `ab.ps1` regression.
- **P1, assembler**: `binaryang.text-form` and the `name` section as binaryang writes them; contract v51 (pins move).
  Gate: wasmrt's bytes equal binaryang's on every corpus file both accept.
- **P2, printer**: the `wasmrt-tools` crate and `wasm2wat`, folded, flat or mixed by the text-form. Gate: the text
  equals binaryang's, and `wat→wasm→wat→wasm` gives the same bytes.
- **P3, optimizer IR and `-O1`**: a tree form from wasmrt's decoder and a writer back; DCE, PickLoadSigns, Vacuum,
  RemoveUnusedModuleElements, MemoryPacking, RemoveUnusedTypes. Gate: `-O1` bytes equal binaryang's, and the
  results are equal on wasmrt and wasmtime.
- **P4, `-O2`**: DeadArgumentElimination, RemoveUnusedBrs, RemoveUnusedNames, OptimizeInstructions,
  PrecomputePropagate, CoalesceLocals, SimplifyLocals, LocalCSE, CodeFolding, Inlining (3 rounds). Gate as P3.
- **P5, `-Os` / `-Oz` / `-O3`**: SSANoMerge, MergeLocals, MergeSimilarFunctions, the -O3 inlining rule, stack IR.
  Gate as P3, at each level.
- **P6, the remaining named passes** (lowerings, asyncify, flatten, …): only those the owner asks for.

P0 is independent and comes first: until it is done, optimized modules can run slower on wasmrt (§3a), and the
owner wants optimized output to be the faster one. Default -O level for `wasm-opt`: decided at P4, by measuring
size AND run time on wasmrt (§3a shows the smallest is not always the fastest).

## 6. Alignment with binaryang (letter C67)

- **One pinned binaryang tag** per wasmrt release, in `cmem/`; the corpus gate runs `bun ../binaryang/main.ts` from
  that tag (read-only, a clone, never binaryang's working tree). A new binaryang tag moves the pin as its own commit,
  with the gate re-run.
- **binaryang is the reference.** A difference is wasmrt's to fix, unless wasmrt shows binaryang is wrong (the
  module's behaviour or the spec); that goes to binaryang as a letter, and binaryang decides.
- **What binaryang is asked for** (C67): the text-form and `name` sections' formats written down as stable, with
  a version; which binaryang flags are the reference (`--enable-all` for the assembler, since wasmrt turns every
  proposal on); its output changes marked in its CHANGELOG (bytes, text or pass order), so wasmrt knows when a new
  pin will move.
- **Features on both sides:** a capability one side adds (a pass, a flag, a section) is written to the other as a
  letter, so both offer the same set; neither writes in the other's tree.

Licensing: the printer and assembler follow binaryang's (MIT, same author) and wabt's formats; the optimizer's passes
derive from binaryen through binaryang, so each file carries binaryen's Apache-2.0 attribution, and `NOTICE` and
`licensing.md` record it (the licensing review class checks it).
