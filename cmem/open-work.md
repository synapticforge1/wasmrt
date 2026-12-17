# open-work.md — the open items, and nothing else

Every item still to do, one per entry. Last verified: 2026-12-17 (5.1.2 released). Done items leave this file for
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

- **After 5.1.0, below the floor:** the comments at `main.rs` 8-13 and 25 still read as if a closed stdout is
  always seen (the 5.1.0 review's re-review 4); the downloaded Linux runtimes in WSL `~/rt` (F1's comparison) to remove.
- **W17 — a Rust toolkit aligned with binaryang** (owner, 2026-12-04: "route B", "align the wat->wasm, wasm->wat,
  and the optimizer with binaryang as built but in rust"; then the port over bun): SCOPED, nothing built.
  [design-w17-toolkit.md](design-w17-toolkit.md) §5 has phases P0 (fuse the `if`-shaped loop; optimized `sum` ran
  38% slower), P1 (assembler: binaryang's sections; contract v51), P2 (printer), P3-P6 (the optimizer, by -O level).
  C67 answered (binaryang, 12-04: all agreed); P1 waits on binaryang's release and section specification,
  whose tag it will send. P0 can start now.
- **W18 — complete WASI preview 0 and preview 1** (owner, 2026-12-17: "after we have included all of the preview 0
  and 1 features"). Not started. Preview 1 (36 of 46 calls work): `poll_oneoff` (clock waits first, then fds),
  `fd_filestat_set_times` and `path_filestat_set_times` (now `NOSYS`), `fd_fdstat_set_rights` (narrowing only),
  `proc_raise` and `fd_allocate` as wasmtime answers them, sockets on host-opened listeners (a CLI flag and
  `sock_accept`/`recv`/`send`/`shutdown`). Preview 0 (`wasi_unstable` gets preview 1's layout today): a front end for
  `fd_seek`'s whence order, filestat's 32-bit link count, and the clock subscription's extra field; first a real
  preview 0 guest to confirm those. A MINOR and a contract version.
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
  and JSC, 1 MiB at rest (loaders.md, phase 4). Linking added the same day (573,232 B). Next levers: the wasm stack size (most of the 1 MiB), the WASI
  backend split (step 3), a browser page, and the register machine for speed.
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
- **C65 / W16 — interpreter speed** (owner, 2026-12-04: "figure out where the extra slow down occurs, then
  recommend"; then "I want all items that increase the speed"): [design-w16-interpreter-speed.md](design-w16-interpreter-speed.md).
  Items 1-5 built and measured (§5), `8d5eb38`, in 5.1.0: `sum` −26%, load/store −35%, sort + map −31% vs 5.0.3.
  Next: item 6, the register machine: SCOPED 2026-12-17 (owner: "scope the design"),
  [design-w16-register-machine.md](design-w16-register-machine.md); decided (§7, owner 12-17): a measured spike,
  after W18; the slot ops private (outside H10); on past the spike at 1.5x or better. C65 answered.
- **C66 — rsxtk's S1 and H1** (owner, 2026-12-04: "review and fix the found items"): both fixed with tests that
  fail on 5.0.3 (`8d5eb38`); `security-model.md` corrected. H2, added later (frames' memory unbounded): fixed, frames
  waiting on calls charged against `max_memory_bytes` (contract v50), and the grow regression H1 had made fixed with
  it. All answered; rsxtk closes the letter once it verifies the release. Addendum 2 (12-17, rsxtk on 5.1.1): S1, H2,
  H1 (memories) verified; H3 (tables, frames abort) and H4 (file writes gathered) fixed in the tree (owner, 12-17:
  "go ahead"), tests `a_table_the_host_cannot_allocate_is_refused_not_an_abort` and `file_write_streams.rs` fail
  on 5.1.1; the table-entry accounting kept at 8 and written as contract v53 (owner). The 5.1.2 review added
  bounded file reads and stdio writes, fallible GC arrays and a 128 KiB path cap. RELEASED in 5.1.2 (12-17);
  answered in C66 with the version; rsxtk verifies and closes. Residual: a running frame's operand stack past its first 4 slots grows infallibly.
