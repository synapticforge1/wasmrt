# Consumers — who links wasmrt, and through which surface

wasmrt's reason to exist: be the engine the **`universalWasmLoader-*`** projects run on, replacing
wasmtime. Full survey: `docs/port/07-loaders-api.md` + `docs/port/08-loader-survey-consolidated.md`.
Loaders live at `../universalWasmLoader` (10 language loaders; path corrected 2026-12-18). Read 2026-12-18: none runs on
wasmrt yet. C, V, Zig, Py, Rust and .NET use wasmtime; Go uses wazero; the JVM uses Chicory; JS and Dart use the host's
`WebAssembly` with their own minimal WASI shim. No loader's own code grants a guest a directory (SPEC §10's WASI is I/O only).
🔒 **Owner, 2026-12-18: "in the future they will have the wasmrt.h instead of wasmtime."** So the wasmtime loaders
(C, V, Zig, Py, Rust, .NET) move to `wasmrt.h`; Go (wazero) and the JVM (Chicory) were not named. W19's browser work
must leave the native library's WASI (real folders, real console) as it is.

## 🔒 TWO consumer surfaces, not one (owner, 2026-08-11)

Until now this file assumed every consumer arrives through `wasmrt.h`. That is no longer true, and the
distinction is **load-bearing for the size and speed work** — the two surfaces have different levers, so
a win in one can be invisible in the other (`vision.md`).

- consumer: **`rsxtk`** — links: `wasmrt-core` **rlib** · surface: **native Rust API** — no C ABI, no cdylib, no
  FFI · notes: 🆕 **Takes wasmrt BY DEFAULT** (owner). Rust-to-Rust, so calls are direct and the C ABI is not in the
  path at all.
- consumer: **`wasmtk`**, **`universalWasmLoader-*`** — links: `wasmrt_capi` cdylib / staticlib · surface:
  **`wasmrt.h`** (75 functions, counted 2026-10-24; below) · notes: wasmrt is an **entrant competing for inclusion**
  here, judged on smallest + fastest binary — not a foregone conclusion.

⚠️ **What this changes for optimization work:** for rsxtk the number that matters is *what LTO leaves in
rsxtk's final binary* — cross-crate dead-code elimination, generic bloat, and whether unused subsystems
(the WAT assembler, the `.wast` runner, WASI) actually drop out when unused. For the C consumers it is
the **shipped 493.5 KiB cdylib** plus per-call boundary overhead, and **nothing** is dead-code-eliminated
because every exported symbol is reachable by definition. ⚠️ **The rlib figure has never been measured**,
which means the *default* consumer's artifact is the one with no number on it — logged as T11 work.

## `rsxtk` — READ, not assumed (2026-08-11)

**`../rsxtk`** (a sibling of this repo) — v0.4.4, MIT/Apache, edition 2024,
`github.com/synapticforge1/rsxtk` (moved from the owner's personal account; redirect verified 2026-10-21). *"A high-performance Rust WASM Toolkit for managing and running WASI
scripts, WAT, and WASM modules."* **One source file, `src/main.rs`, 463 lines.** Release profile:
`lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, `opt-level = 3`.

**It runs on `wasmtime` 40.0.1 today** (`default-features = false`, features `cranelift`, `runtime`,
`component-model`) plus `wasmtime-wasi` 40.0.1 (`p1`). **wasmrt's job is to replace those two.**

The engine surface it actually touches is **narrow** — this is the whole of it:

| rsxtk uses | wasmrt equivalent | status |
| --- | --- | --- |
| `Engine`, `Store`, `Module`, `Linker`, `Val`, `ValType` | `interp::{Instance, Store, Value}`, `module::Module`, `validate` | ✅ present |
| `Config`, `OptLevel`, `cranelift_opt_level` | — | n/a: **no JIT to configure** |
| `wasmtime_wasi::WasiCtxBuilder`, `p1::{self, WasiP1Ctx}` | `wasi::WasiCtx`, `wasi::link` | ✅ present |
| `preopened_dir(.., DirPerms::all(), FilePerms::all())` | `WasiCtx::preopen_dir(.., rights)` | ✅ present — and **stricter by default** (symlink *creation* denied unless opted in) |
| `wasmtime_wasi::I32Exit` downcast | `shared.borrow().exit_code()` | ✅ present |
| `wat::parse_bytes` (the `wat` crate) | `wasmrt_core::wat::assemble` | ✅ present — corpus figure UNVERIFIED, see `testing.md` (2026-08-19) |
| `wasmprinter::print_bytes` (wasm → wat) | — | ❌ **wasmrt has no printer** |
| `walrus::Module::from_buffer` (×2, module rewriting) | — | ❌ **wasmrt has no rewriter** |

⚠️ **The two ❌ rows are NOT blockers and must not be treated as scope.** `wasmprinter` and `walrus` are
*toolkit* functions — printing and rewriting modules for rsxtk's own subcommands — not engine functions.
They stay as rsxtk dependencies whichever runtime wins. Only `wasmtime` + `wasmtime-wasi` are in play.

🆕 **`component-model` is enabled in rsxtk's `Cargo.toml` and NOT used anywhere in `src/`** — zero
component APIs, verified by grep. It is a dead feature flag paying compile time and binary size for
nothing. **This matters because it looks like a blocker and is not:** wasmrt excludes the component model
by owner decision (`vision.md` — WASI stays preview 1), so an unread `Cargo.toml` would suggest rsxtk
needs something wasmrt will never have. It doesn't. *Worth telling the rsxtk owner regardless.*

### 🔒 `.cwasm` will NOT be the default — plain `.wasm` will, for cross-platform compatibility (owner, 2026-08-11)

rsxtk currently leans on `.cwasm` hard: `engine.precompile_module()` writes a `<stem>.cwasm` into a cache
keyed by mtime, and loads it back through **`unsafe { Module::deserialize_file(..) }`** (plus a `"cwasm"`
extension arm). The owner is demoting that path.

**This is a decision that favours wasmrt, and the reasoning generalizes:**

- A `.cwasm` is **target-specific machine code** — bound to the host ISA *and* to the exact wasmtime
  version that produced it. It is the opposite of a portable artifact, which is precisely the owner's
  stated reason for dropping it.
- `Module::deserialize_file` is **`unsafe` for a real reason**: wasmtime cannot validate precompiled code,
  so a tampered or stale cache file is arbitrary native code execution. wasmrt is
  `#![forbid(unsafe_code)]` in core and has **no deserialize path to attack**.
- **wasmrt is an interpreter, so there is no AOT artifact at all** — no cache directory, no invalidation
  logic, no version-tied file, no `unsafe`. It runs the portable `.wasm` on every platform identically.
  The whole `precompile → cache → mtime-check → deserialize` apparatus (≈50 lines of rsxtk) simply
  disappears.
- ⚠️ **The honest cost, which wasmrt must own:** without a JIT, sustained hot loops are slower — that
  tradeoff is accepted in `vision.md` ("win short-lived / native-FFI, not hot loops"). But once `.cwasm`
  is not the default, **wasmtime pays its compile cost on every run too**, which is exactly the
  cold-start regime wasmrt is built to win (4.48 ms at 48 KB). **This should be measured, not asserted**
  — rsxtk-on-wasmtime vs rsxtk-on-wasmrt, same machine, same modules, cwasm disabled. Logged for T11.

⚠️ **Method note:** this section replaced one that said rsxtk "has not been inspected — its requirements
are unknown", written minutes earlier because `../rsxtk` was not a sibling directory. Reading the actual
463 lines took one command and produced a dead feature flag, two non-blockers correctly identified as
non-scope, and a measurable competitive argument. *`best-practices.md` §2.3 — run it, don't recall it —
applies to consumers as much as to reference implementations.*

## Architecture (reconciles the "canonical ABI" language)

Each loader is a HIGH-LEVEL library that loads a **core `.wasm` + a `.wit` sidecar** produced by
`wasmtk` (TS→wasm) and applies the **Component-Model Canonical ABI ITSELF** over that core module —
writing string args into guest memory via the module's exported **`cabi_realloc`**, reading
callee-allocated `[ptr,len]` returns, calling **`cabi_post_<name>`** (their "SPEC v3.0.0"). No loader
uses any component-model API. **That marshalling is the LOADER's job — NOT the runtime's.** So
`wasmrt.h` provides only the **engine primitives** the loaders call; the Canonical ABI stays in the
loaders. (This is what the original kickoff prompt's `cabi_realloc`/`cabi_post_*`/WIT language was
about — it belongs here, not in the runtime.)

## `wasmrt.h` = the engine surface the loaders call (the survey asked for ~38 functions; the header has 75, counted 2026-10-24 from `surface/current.txt`)

The C loader (`universalWasmLoader-c/universal_wasm_loader.h`, `uwl_*` public API) uses wasmtime's
**`wasmtime_*` store/context/linker/typed-val model** (not the standard wasm-c-api instance/func
model). The union wasmrt.h must expose:

- Engine + compile module (from bytes); store/context with per-instance memory.
- **Linker:** host-func define, `define_wasi`, unknown-imports-as-traps, instantiate.
- WASI **preview 1** subset actually imported: `fd_write` (iovec→stdio), `proc_exit`, `random_get`,
  `clock_time_get`, `environ/args` sizes+get, `fd_close`, `fd_fdstat_get`, `fd_seek`. Config = inherit
  stdout/stderr (preopens/env/args optional adds).
- Reactor `_initialize` once post-instantiate.
- Export invoke by name: typed args, **0 or 1 result** (typed fast path for `cabi_realloc`/`cabi_post`/
  `__malloc`).
- Raw linear-memory `data` + `data_size` — the loaders marshal by hand, including **from inside a
  host callback via a Caller/`caller_export_get("memory")` handle.**
- Exported global read; traps/errors with messages.

**NOT needed by any loader** (omit from wasmrt.h, still full parity): tables/indirect, **multi-value
returns**, `memory.grow`, threads, SIMD host-calls, the whole component API. *(The engine still
EXECUTES full-parity modules — a module may use SIMD internally; the host API just never exposes it.)*

## The load-bearing gap over wazmrt's shape

wazmrt's C ABI is the standard wasm-c-api, whose host-func callback gets **no handle to the caller's
memory**. But essentially every loader's host imports need exactly that — read guest memory in a
callback and return a value. So **`wasmrt.h` adopts wasmtime's caller-based callback model**
(`wasmrt_caller_get_memory`). The interp layer already supports it (`HostFunc.native_env` ctx); the
C-ABI surface must expose it.

## ABI strategy + targets (decided 2026-07-17)

- **Strategy:** clean lean **`wasmrt_*` C ABI (wasmtime-*shaped*, our names) + a native `wasmrt` Rust
  crate.** No exact-wasmtime-symbol compat shim. Owner owns the loaders and updates them.
- **✅ SHIPPED at T8 / v0.9.0 (2026-08-06): `crates/wasmrt-capi/include/wasmrt.h`**, ~74 functions. That
  is now the authority; `docs/port/wasmrt.h.draft` is a **historical artifact** — do not read it as the
  current shape. **Four things in the draft did not survive contact with the code**: its per-proposal
  config toggles (core had no gating at all, so they would have been silent no-ops — gating was built
  for real), `wasmrt_linker_t` (core resolved imports *positionally*; a name-based `Linker` now lives in
  core), a store-attached WASI config (WASI is per-module), and `wasmrt_trap_message` promising
  "+ backtrace text" (there are none — the frame API ships its shape but reports 0 until T9). The
  draft's `wasmrt_config_set_tail_call` was **dropped outright**: that proposal is unimplemented, so the
  toggle would have gated nothing while reading as a security control.
- **What the loaders get.** Everything the ~38-fn survey called for: engine/store/linker, host functions
  with a **caller** handle (`wasmrt_caller_read`/`_write`), `define_wasi`,
  `define_unknown_imports_as_traps`, reactor `_initialize`, call-by-name with typed args, **raw
  `wasmrt_memory_data` + size** for hand-rolled Canonical ABI marshalling, exported-global reads, and
  traps/errors with messages. Plus two the survey did not ask for and embedders will want: **restricting
  which proposals a guest may use**, and **capping its memory / call depth / GC objects**.
- **One caveat to carry into the loader ports:** `wasmrt_caller_get_memory` always returns `false`. A
  durable memory handle must be tagged against a live store, and during a callback the store is
  mid-borrow. Use `wasmrt_caller_read`/`_write`/`_memory_size` inside callbacks — which is what the
  loaders actually need; the handle form exists so the wasmtime-shaped call sequence compiles.
  Since 2026-11-25 a callback that uses its OWN store anyway (`wasmrt_func_call`, `wasmrt_memory_data`, a
  handle check, `wasmrt_store_delete`) is refused — "the store is in use", NULL, false or 0 — not undefined.
- **A second, smaller caveat (2026-08-08):** **imported memories now link, but only from Rust.**
  `Linker::define_memory` and `Imports::with_instance_memory` are core-only — the C ABI has no
  `wasmrt_linker_define_memory`, because no surveyed loader needs one (they instantiate one module per
  store, with the guest *defining* its memory and the host reading it via `wasmrt_memory_data`). Adding it
  is additive when a loader does need it; `abi_version()` would stay 1. **Imported *tables* are refused in
  both layers** and that refusal is deliberate, not a gap — see `known-issues.md`.
- **What did change for embedders (2026-08-08):** imports are now **type-checked at link time**, so a
  wasm→wasm import whose signature or global type disagrees with the declaration fails to link instead of
  running. Host callbacks are unaffected — a `HostFunc` carries no declared signature, so the C ABI's
  `wasmrt_linker_define_func` is still trusted to match what the guest declared.
- 🆕 **A listener for the guest (W18, 2026-12-18, since 5.2.0):** `wasmrt_wasi_config_tcplisten(config, "addr:port",
  &bound_port)` binds at once (an error names the address), reports the port (`:0` takes a free one), and the
  guest gets it after the preopened directories, as the CLI's `--tcplisten`. Not asked by a loader; W18's gap.

Three substrates today; **all 10 loaders are eventual targets, phased by effort:**

| Phase | Loaders | Mechanism |
|---|---|---|
| 1 | **c, v, zig** + **rs** | `wasmrt.h` C ABI (v/zig via the C loader) + a native `wasmrt` Rust crate for rs (free — wasmrt is Rust). |
| 2 | **dotnet, py** | thin bindings over `wasmrt.h` (replace the Wasmtime-NuGet / wasmtime-py packages). |
| 3 | **go** (was wazero), **jvm** (was Chicory) | FFI `wasmrt.h` via cgo / JNI-or-Panama. |
| 4 | **js, dart** | run guests through **wasmrt compiled to wasm32** (wasm-in-wasm) — the embed-inside-a-wasm-host vision; heaviest, last. |

🆕 **Measured 2026-12-17 (owner asked whether wasmrt-in-wasm could stand in for WASI preview 2 / 3):** the `wasmrt`
CLI builds UNCHANGED for `wasm32-wasip1` (`cargo build -p wasmrt --target wasm32-wasip1`): 1,006,008 B. Run under
wasmtime 51, it runs guests correctly, and a Rust guest's file write passes through both WASI layers. Median of 3,
whole process: `sum(1e7)` wasmtime direct 41 ms, wasmrt native 198, wasmrt.wasm on wasmtime 1,230; Rust `fib(30)`
42 / 122 / 566. So one layer of wasm costs wasmrt about 5-6× here, including wasmtime compiling the 1 MB runtime
on every run. Not measured in a browser.

🆕 **The lean runner, `crates/wasmrt-web` (W19; owner, 2026-12-17: "create that added crate and test it"):** a
`cdylib` for `wasm32-wasip1` with 11 exports (`wr_*`, one exchange buffer; no raw-pointer code) and a JS binding
with a minimal WASI shim (`js/wasmrt-web.mjs`). **561,358 B against the full build's 1,006,008 (−44%), with no
feature flags in core:** LTO already drops the assembler, the `.wast` runner, `pin` and the CLI when nothing reaches
them (none of their strings remain). Measured in-process on Deno 2.9.9 (V8) and Bun 1.4.5 (JavaScriptCore), runner
loaded once, median of 5:

| | Deno | Bun |
| --- | --- | --- |
| runner load (compile + instantiate) | 1.4 ms | 5.4 ms |
| runner memory at rest | 1,088 KiB | 1,088 KiB |
| `sum(1e7)`: host engine direct / wasmrt-web / full CLI build | 2.5 / 298 / 310 ms | 2.5 / 255 / 255 ms |
| `fib(30)` (Rust, WASI): direct / wasmrt-web / full CLI | 1.4 / 202 / 206 ms | 2.0 / 156 / 172 ms |
| memory after `fib(30)`: direct / wasmrt-web / full CLI | 1,088 / 2,688 / 2,752 KiB | the same |

Read: (1) the lean build is no faster than the full one (same interpreter); it is smaller. (2) In a JS engine the
runner is only 1.3-1.6× slower than NATIVE wasmrt (198 ms, 122 ms): the 5-6× on wasmtime above was mostly
wasmtime recompiling the 1 MB runtime per process. (3) Against the browser running the guest itself, it is about
100× slower on compute: the case for the runner is what it adds (WASI, linking, isolation), not speed. (4) Memory:
1 MiB at rest is mostly Rust's default 1 MiB wasm stack; a guest costs about its own memory plus 0.5 MiB.
Correct on both engines: guest memory in and out, WASI output through two layers, the same answers as direct.
Not yet in a browser page; not in any gate; `publish = false`.
🆕 **Linking (2026-12-17, with the CLI's `--preload`, contract v51):** every instance in ONE store; `wr_define`
publishes an instance under a name for later modules to import, `wr_reset` empties the store (`wr_drop` only forgets
a handle). Checked on Deno and Bun: a module refused without its library, `go(21)` = 42 through it, a WASI command's
status through it, memory steady over 200 resets. 573,232 B (+11,874 for the linker); timings unchanged.
🆕 **Phase 5, W19 levers (2026-12-18; owner: "fix the remaining items from … W19"), `b23055b`:**
- **Stack: 256 KiB** (`crates/wasmrt-web/build.rs`, wasm targets only; was the toolchain's 1 MiB). Measured on Bun with
  builds at 64 / 128 / 256 KiB, a fresh runner per probe: a guest call level costs the runner ~242 B (`call`),
  ~305 B (`call_indirect`; the same with a WASI write at the bottom), so the 512-deep cap needs ~156 KB. At 128 KiB
  `call_indirect` overran at 430 deep, an out-of-bounds access in the host after which the runner is unusable;
  at 256 KiB every shape traps "call stack exhausted" at the cap. Memory at rest: 1,088 → 320 KiB.
- **Speed** (the register machine, W16 phase 3), median of 5, runner loaded once: V8 (Deno 2.9.9) `sum(1e7)` 149 ms
  (HEAD `cf0bef4` 183, 5.1 298), Rust fib 23 (30); JSC (Bun 1.4.5) `sum(1e7)` 94 (98; 5.1 255), Rust fib 18 (17).
- **A browser page,** `crates/wasmrt-web/js/index.html`: pick a module, call an export or run a WASI command;
  query parameters run it without a click and can post the output back (`report=`). Checked in headless Edge.
- **`scripts/web-check.ts`** builds the runner and checks it in Bun (memory at rest ≤ 384 KiB; 4,096-deep recursion
  in four shapes traps at the cap and leaves the runner sound; `sum`, linking, a WASI command and its argv), with
  `--browser <chrome or edge>` the page too. A 128 KiB runner fails it (6 checks). Not in the release gate.
- **Size: 600,896 B.** WASI is 102,766 B of it (498,130 with the guest's WASI unlinked): the most step 3 (a JS
  WASI backend) could save. binaryang's `wasm-opt` refuses the runner (nesting past its 256 levels); binaryen 132
  `-Oz` gives 532,036 (−11.5%), the same speed; not adopted (W17 aligns with binaryang). Steps 2-5 are the owner's.
- **Files, W19 step 3 phase 1 (12-18, uncommitted):** every WASI guest gets the runner's in-memory tree as `/`
  (`wasi::vfs`; `runner.fs.put / get / text / mkdir / remove / list`; the page's drop zone). 645,881 B (+44,985);
  speed unchanged within noise. Measured and checked: design-w19-wasi-backend.md §7. The C ABI has no call for it
  yet (additive later, if a loader wants an in-memory folder); native WASI is untouched.
- **WASI through the C API vs the web runner** (owner, 12-18: "make sure that the wasi runs on the capi as fast and
  efficiently as on the webapi"). Measured on 12-18 with one WAT guest (each export loops n times), release builds,
  best of 7, ms. C API: static `libwasmrt_capi.a` + gcc -O2, stdout to NUL. Web: `wasmrt_web.wasm` + `wasmrt-web.mjs`.
  | export | n | C API | Bun 1.4.5 | Deno 2.9.9 |
  |---|---|---|---|---|
  | `sum` (no WASI) | 1e7 | 70 | 97 | 172 |
  | `clock_time_get` | 1e6 | 72 | 130 | 261 |
  | `random_get` (16 B) | 1e6 | 69 | 71 | 83 |
  | `fd_write` (8 B) | 1e6 | 376 | 295 | 803 |
  Not like-for-like on `fd_write`: natively each call is a real OS write (std's line-buffered stdout, and the 8
  bytes end in `\n`), while the web runner's shim only appends to a JS array. Memory was not compared.
- **What buffering the guest's stdout would save** (owner asked, 12-18). Same guest, 1e6 × 8-byte `fd_write`, on the
  core through a scratch Rust program (`WasiCtx` default vs `with_stdout_writer(BufWriter)` vs `capture_output`),
  best of 7, flush counted. ns per write:
  | stdout goes to | unbuffered (today) | 8 KiB buffer | 64 KiB buffer | in memory |
  |---|---|---|---|---|
  | NUL | 372 | 109 | 109 | 112 |
  | a pipe | 1,605 | 113 | 110 | 109 |
  | a file | 13,691 | 128 | 111 | 110 |
  So ~110 ns is the WASI call plus the copy; the rest is one OS write per call. Only guests that issue many small
  writes gain (a Rust guest's own std already sends one `fd_write` per line). A buffer would delay output, so it
  must flush at exit, on a trap, at store delete and before a stdin read. Not built: an additive, opt-in C call.
