# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-18 (after W16 phases 2-3, W18's two gaps, W17 P0 measured and W19's levers). Done items leave this file for
`archive/` (the file up to 2026-11-23, and items closed since: [archive/open-work-to-2026-11-23.md](archive/open-work-to-2026-11-23.md));
where the project stands: [STATE.md](STATE.md); each release's record: [release.md](release.md).

## Open

W9, W11, W12, W13 and R1 shipped in 5.0.0 (2026-12-02), W14 and W15 in 5.0.2, Align in 5.0.3 (2026-12-04); all moved to the archive.
5.1.0 (released 2026-12-17) carries W16 items 1-5, C66's fixes, contracts v47-v52 as built, `--preload` and the
below-floor notes; 5.1.1 (the same day) only the checked release script; 5.1.2 (the same day) C66 H3 / H4 and
the review's fixes (release.md).

- **C64 — the contract's pen** (owner, 2026-12-04; owner: "proceed with Item 3"): v47 mirrored, measured and built;
  wazmrt's findings measured ((a) built, (b)-(d) met); v48 written (record-only). Against wasmtime 51, two rows
  differ: v47's exit 1 on failed output (wasmtime exits 0; kept, by design), and row 1's `n & 0xff`, which v49 aligned
  with wasmtime (owner: 0..=125 is the status, else exit 1). Left: wazmrt mirrors v48-v53 (with the new part `interop-cli-position.md`), builds v49-v51 and notes v52 (a
  stream closed before start on unix: wasmrt cannot see it, documented; the 5.1.0 review's F1); wasmrt closes C64.

- **🆕 W20 — speed against wasmtime over the test files** (owner, 2026-12-17: "we need a run to check speed of
  execution between wasmtime and wasmrt for the test files. if we are seeing great differences … seek out the code
  sections that are slowing the execution down and optimize them as much as possible for speed, and memory
  efficiency"). Before the next release, after W18 (owner, 12-17: "proceed with items 1 through 5 before we do the
  next release", this added as the sixth). A timed run of both engines over the test programs (CPU time, best-of,
  alternating; vision.md's method), then profile the largest gaps and fix them; measure memory too. Builds on C65 /
  W16's figures (design-w16-interpreter-speed.md). **RUN AND BUILT 12-18, `8c942d5`** ([design-w20-speed.md](design-w20-speed.md)):
  compute gap, floor subtracted, `sum` ~29x, `ldst` ~42x, `fib` ~17x, rust `work` ~7x; wasmrt ahead on start-up
  and rust `fib`, 3-7x less memory. Built: loop rotation (exact budget, new test), memory 0 looked up once, one range
  check per load / store, `Return` reuses the frame, cross-memory / cross-table copies without a temporary; `sum`
  −20%, `ldst` / `fib` −5%, `work` −2%. All checks green, `exec-diff` 0 differences. Left (§5): calls
  without recursion, 8-byte slots (a MAJOR), superinstructions, a JIT. 🔒 Owner, 12-18: "A: calls without
  recursion", then "start all of the structural options that prove to provide speed gains": each built as a
  measured spike, kept only on a measured gain; B's public-type change asked before it ships (a MAJOR); D not
  started (`forbid(unsafe_code)`; the owner's to lift). **Measured 12-18** (design-w20-speed.md §6): A no gain,
  reverted; C kept (two fused pairs, `work` −2..−5%; `fe68918`, all checks green); B proved by a spike (`sum`
  −16%, `fib` −15%) and buildable with NO public change (slots narrow inside the register machine only): the
  build proposed; owner, 12-18: "start building B": BUILT, `eb5bf4a` (`fib` −15%, `ldst` −9%, `work` −8%, `sum` −4% vs
  `fe68918`; all checks green; §6). D skipped (owner, 12-18), to come back to only if nothing better is found;
  closure compilation (owner, 12-18: "try the closure compilation"): spiked, NOT KEPT: `sum` 2.1×, `ldst`
  1.6× slower (design-w20-speed.md §7). W20's structural options are done: B and C kept, A, D, closures not.
- **🆕 W21 — buffer a guest's stdout by default when it is not a terminal** (owner, 2026-12-18: "buffered by
  default when output isn't a terminal"). Not started, not scheduled. Measured (loaders.md, phase 5): unbuffered
  `fd_write` costs 372 ns (NUL), 1,605 (pipe), 13,691 (file); buffered ~110 in all three. Shape, as C's stdio: a
  terminal stays written per line; a file or pipe gets a buffer (8 KiB measured enough); a config call forces either
  mode. Must flush at exit, on a trap, at store delete, before a stdin read and on `fd_sync`; a failure found at a
  flush reaches the guest's next write or the exit result (today's closed-pipe contract must still hold). Check
  first what `fd_fdstat_get(1)` reports: wasi-libc guests already buffer when fd 1 is not a terminal. Same for stderr?
  Unasked: stderr stays unbuffered unless the owner says otherwise.
  🔒 **Owner, 12-18: "The result of the buffering should always be first in first out."** Bytes reach the OS in the
  order they were written, across every writer, not only within one stream: so (a) any stderr write flushes the
  stdout buffer first (`2>&1` into one file keeps its order); (b) ONE buffer per OS stream for the whole process,
  shared by every guest and store, never one per guest; (c) the buffer is flushed before control returns to the
  host (each call, instantiate, and host callback), so the host's own writes land after the guest's. A test per rule.
- **C71 — rsxtk on 5.1.2: H5, C1, C2, C3** (owner, 12-17: "yes"): FIXED, unreleased: H5 the operand stack grows
  fallibly (`room!`; since W16 phase 3 the whole frame is reserved at entry, nothing grows), C1 the decode and validation reports, C2 every WASI result slot checked before any I/O, C3
  the core crate's licence expression. After the release: C71's answer bullet naming the version. C72 (wasmrt to
  wazmrt, 12-17) tells wazmrt the same four apply to it; uncommitted in the workspace.
- **W17 — a Rust toolkit aligned with binaryang** (owner, 2026-12-04: "route B", "align the wat->wasm, wasm->wat,
  and the optimizer with binaryang as built but in rust"; then the port over bun): SCOPED, nothing built.
  [design-w17-toolkit.md](design-w17-toolkit.md) §5 has phases P0 (fuse the `if`-shaped loop; optimized `sum` ran
  38% slower), P1 (assembler: binaryang's sections; contract v51), P2 (printer), P3-P6 (the optimizer, by -O level).
  C67 answered (binaryang, 12-04: all agreed); P1 waits on binaryang's release and section specification,
  whose tag it will send (none by 12-18: its latest tag v4.2.0, no letter after C67). **P0 MET by the register
  machine, 12-18** (owner: "fix the remaining items from W16, W17, and W19"; no code of its own): the `-Oz`
  shapes run as fast as the plain ones (release, CPU best of 7: `sum` 359 / `sum-Oz` 359 ms, `ldst` 766 /
  `ldst-Oz` 734), where the stack loop ran `sum-Oz` 33% slower (906 / 1,203); the stack loop is gone (W16 phase 3).
  ⚠️ For W19: binaryang's `wasm-opt` refuses `wasmrt_web.wasm` ("nests deeper than 256 levels, binaryang's limit
  on every runtime"); binaryen 132's `-Oz` makes it 532,036 B from 600,896 (−11.5%), speed level (not adopted).
- **W18 — complete WASI preview 0 and preview 1** (owner, 2026-12-17: "after we have included all of the preview 0
  and 1 features"; then "proceed with items 1 through 5 before we do the next release"). **BUILT 2026-12-17,
  uncommitted:** every preview-1 call answers (`poll_oneoff`, both set-times, rights narrowing, `proc_raise` /
  `fd_allocate` NOTSUP, clocks by id, sockets on `--tcplisten` listeners), preview 0's three layouts, contract v54
  (`interop-wasi.md`, measured against wasmtime 51; four ⚖️ choices). Tests in `wasi/mod.rs` and
  `cli_tcplisten.rs`; WASI tests also pass on linux. **Both gaps closed 12-18, `b23055b`** (owner: "fix the W18
  gaps"): a preview 0 guest made by `rustc` (`tests/wasi-p0/p0_guest.rs` → `.wasm`, no_std, its imports from
  `wasi_unstable`; byte-identical to wasmtime `-S preview0`; with preview 1 names 9 of 14 lines differ), run by
  `cli_wasi_preview0.rs`; and the C ABI's `wasmrt_wasi_config_tcplisten(config, addr, &port)` (binds at once,
  after the directories; two tests, the wiring's removal fails one; C gate PASSED; loaders.md). Surface re-baselined, `5041d28`.
- **W19 — later, after W18: wasmrt in wasm for browsers** (owner, 2026-12-17: "flesh this idea out further later
  on … This would be a real benefit for browsers specifically"). wasmrt compiled to wasm hosts preview 0/1 guests
  and links module to module, giving browsers part of what preview 2 / 3 offer: a shared module-to-module conversion
  layer from `.wit` (agreed with the loaders' SPEC §4), and blocking calls suspended through JSPI or asyncify.
  Measured: loaders.md, phase 4 (the CLI builds unchanged for `wasm32-wasip1`, 1.0 MB; 5-6× slower than native).
  Before it is practical (owner, 2026-12-17: "future optimizations for size, speed and memory usage later for this
  idea to be practical for browsers and elsewhere"), each measured on the wasm build, not the native one:
  size (the lean runner: 573,232 B with linking; next `wasm-opt -Oz` from W17), speed (1.3-1.6× native wasmrt in V8 and JSC;
  W16 item 6, the register machine), memory (1,088 KiB at rest, mostly the default 1 MiB wasm stack; a guest adds
  about its own memory plus 0.5 MiB).
  **Built 2026-12-17 (owner: "lets create that added crate and test what it can do"): `crates/wasmrt-web`**, step 1
  of the shape below, experimental and unpublished: 561 KB (−44%, by LTO alone), 1.3-1.6× native wasmrt on V8
  and JSC, 1 MiB at rest (loaders.md, phase 4). Linking added the same day (573,232 B).
  **Levers done 12-18, `b23055b`** (owner: "fix the remaining items from … W19"; loaders.md, phase 5): the
  stack 256 KiB (`build.rs`; measured per call level, 1,088 → 320 KiB at rest), the register machine (V8: `sum(1e7)`
  149 ms vs 183 at HEAD and 298 at 5.1; JSC 94 vs 255), a browser page (`js/index.html`, checked in headless
  Edge), and `scripts/web-check.ts` (builds and checks it; `--browser`). 600,896 B. **Step 3, WASI behind a
  backend JS supplies: intent AGREED 12-18** (owner: "I agree with the design intent and the savings noted"):
  shape B (the rules stay in the core), first a virtual directory; scoped in
  [design-w19-wasi-backend.md](design-w19-wasi-backend.md). **D1-D4 decided 12-18** (owner: "D1: in the runner,
  D2: yes, D3: Additive, D4: Build Phase 1 before W20"). **Phase 1, the virtual directory, BUILT 12-18
  (`c6bb05f`, surface `a26525e`; the design's §7):** `wasi::vfs`, the runner's tree as every guest's `/`, `wr_fs_*`, the page's
  files; checked against a host directory (122 calls) and, by a rustc-built `std::fs` guest, against the CLI in
  Bun and headless Edge. 645,881 B (+7.5%), speed unchanged. Next in step 3: phase 2 (the host filesystem out of
  the runner; WASI was 102,766 B of it), then 3-4. Steps 2, 4, 5 not started; `-Oz` (W17's note above).
  Proposed shape (2026-12-17, not decided): one engine, a separate lean build. (1) A runner crate, e.g.
  `crates/wasmrt-web`, exporting only load / instantiate / call / memory to a JS host. (2) Cargo features in
  `wasmrt-core`, which has only `std` today: the assembler (`wat.rs`, `sexpr.rs`) and `.wast` runner, about 28% of
  core's lines, and optionally whole proposals for a lean variant. (3) WASI behind one backend interface, so the
  runner calls JS (virtual files, clocks, random) instead of `std::fs`. (4) A small allocator; memory grown on
  demand. (5) Size vs speed variants measured (core is `opt-level = 3` today). Not a second engine: it would have
  to pass the spec suite, the contract and the reviews again, and would drift.
- **C68 — `universalWasmLoader.wasm` on `wasmrt-core`** (ProgrammingLanguageExamples, 2026-12-14): wasmrt answered
  questions 2 and 3 on 2026-12-17 (embed through the wasip1 build, as `wasmrt-web` does; the API and its stability).
  **`--preload NAME=PATH` BUILT 2026-12-17** (owner: "yes add the '--preload name=path' feature so we can utilize
  the wasmrt-web for loading modules"): CLI flag, contract v51 (§2.2 row, §2.4a's thirteenth name), tests
  `cli_preload.rs`, wasmtime 51 agrees; `wasmrt-web` links the same way (`wr_define`, one store, `wr_reset`).
  Released in 5.1.0 (C68 told, 12-17). wazmrt builds v51 (C64).
- **C65 / W16 — interpreter speed** (**phases 2-3 BUILT 12-18, `b23055b`**: see the end of this entry) (owner, 2026-12-04: "figure out where the extra slow down occurs, then
  recommend"; then "I want all items that increase the speed"): [design-w16-interpreter-speed.md](design-w16-interpreter-speed.md).
  Items 1-5 built and measured (§5), `8d5eb38`, in 5.1.0: `sum` −26%, load/store −35%, sort + map −31% vs 5.0.3.
  Next: item 6, the register machine: SCOPED 2026-12-17 (owner: "scope the design"),
  [design-w16-register-machine.md](design-w16-register-machine.md); decided (§7, owner 12-17): a measured spike,
  after W18; the slot ops private (outside H10); on past the spike at 1.5x or better. C65 answered.
  **Phase 0 (spike) PASSED the gate, 12-17** (`a82560f`): `sum` 2.87x, `ldst` 2.29x vs 5.1.2. The stack path's
  ~12% loss to C71 H5's per-instruction check FIXED (`room!`, level with 5.1.2).
  **Phase 1 BUILT 12-18, `0a21858`** (design §8): every MVP op, floats, multi-value (`if` with parameters via
  save slots), all loads / stores, globals, `br_table`, `call_indirect`, and one generic op (`K::Fixed`) running
  the stack loop's own code for the numeric classes, bulk memory, tables and segments (`exec_fixed`;
  `indirect_target` and `exec_tables_and_segments` moved out of `run`, shared). Both Rust workloads lower
  100%; the MVP spec files too, but for their reference-type cases (phase 2). vs 5.1.2, CPU min of 9: `sum`
  406 vs 1047 (2.58x), `ldst` 797 vs 1859 (2.33x), `fib` 78 vs 141 (1.81x), rust `work` 172 vs 375 (2.18x); CLI
  1,305,600 bytes (+5.1% on 5.1.2's 1,242,112). Checked: 709 tests and spec 64,603/0/0 with it on AND off,
  clippy std and no_std, `scripts/regs-diff.ts` (NEW: on vs off over `wasm-tools smith` modules) 500 modules,
  0 differences. Open: `sum` was 375 before the full-width load / store kinds were split out (placement; the
  rare arms now `#[cold]`); phase 2 (references, SIMD, exceptions, tail calls, GC, atomics), phase 3.
  ⚠️ `46b20ea` (pushed) breaks the gate's no_std build (`regs_disabled` used `std`): FIXED in this tree.
  Noted for W20: peak memory ~0.3-0.8 MiB above 5.1.2 on these workloads (after phase 3: +0.2 / −0.2, see below);
  `TableCopy` between two tables copied through an infallible `to_vec()`: FIXED in W20 (12-18, `8c942d5`), with
  its twin in `memory.copy` between two memories (design-w20-speed.md §3).
  **Phase 2 BUILT 12-18** (design §8): everything else lowers (control flow of every kind, `br_on_*`, calls,
  tail calls, both exception encodings via handler tables and landing pads; every data instruction through
  `K::Fixed` / `K::Exec` on `exec_fixed`; a final "fits" check). 0 spec bodies unlowered. **Phase 3 BUILT 12-18**:
  the stack loop, fusion, labels, control-flow tables and `WASMRT_NO_REGS` removed (interp.rs −2,000 lines); a
  body that does not lower (unvalidated only) traps `UnsupportedInstruction` at its first call; `fixed` goes
  straight to `gc_load` / `gc_store` for the struct / array field ops (a struct loop was 5% slower than the
  stack loop through the scratch stack; now 813 ms vs 1,031). `regs-diff.ts` replaced by `exec-diff.ts`
  (this build vs another CLI). vs 5.1.2 (speed.ts, best of 7): `sum` 375 / 1,031, `ldst` 750 / 1,828, `fib` 63 /
  156, rust fib 16 / 31, rust work 188 / 359; SIMD loop level (188); CLI 1,280,512 B (+3.1%). Checked: 711 tests,
  spec 64,603/0/0, clippy std and no_std, the no_std build, the C gate, Miri gate, headers, `exec-diff.ts` vs
  5.1.2: 500 modules, 2,323 calls, 0 differences. Peak memory vs 5.1.2: +0.2 MiB (`ldst`, `fib`), −0.2 (`sum`).
- **C66 — rsxtk's S1 and H1** (owner, 2026-12-04: "review and fix the found items"): both fixed with tests that
  fail on 5.0.3 (`8d5eb38`); `security-model.md` corrected. H2, added later (frames' memory unbounded): fixed, frames
  waiting on calls charged against `max_memory_bytes` (contract v50), and the grow regression H1 had made fixed with
  it. All answered; rsxtk closes the letter once it verifies the release. Addendum 2 (12-17, rsxtk on 5.1.1): S1, H2,
  H1 (memories) verified; H3 (tables, frames abort) and H4 (file writes gathered) fixed in the tree (owner, 12-17:
  "go ahead"), tests `a_table_the_host_cannot_allocate_is_refused_not_an_abort` and `file_write_streams.rs` fail
  on 5.1.1; the table-entry accounting kept at 8 and written as contract v53 (owner). The 5.1.2 review added
  bounded file reads and stdio writes, fallible GC arrays and a 128 KiB path cap. RELEASED in 5.1.2 (12-17);
  answered in C66 with the version; rsxtk verifies and closes. Residual: a running frame's operand stack past its
  first 4 slots grows infallibly (fixed by C71 H5; since W16 phase 3 a frame is reserved whole at entry).
