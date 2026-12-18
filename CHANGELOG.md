# Changelog

All notable changes to wasmrt are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and wasmrt follows
[SemVer 2.0.0](https://semver.org/spec/v2.0.0.html), with each bump checked by a gate (README,
"Versioning"). **1.0.0 is the conformance clear-out**: the official spec testsuite with zero failures,
zero skips and nothing unrun. See [ROADMAP.md](ROADMAP.md) for the stage ladder and the live use-case
matrix.

*Until 2026-08-19, 1.0.0 meant "complete on wasmrt's own terms", and the 0.x releases were a progress
ladder toward it; the ladder was re-cut then, and SemVer adopted 2026-10-24.*

*Through 0.9.0 the target was phrased as full parity with the [`wazmrt`](https://github.com/synapticforge1/wazmrt)
reference oracle; that anchor was retired 2026-08-11 when the two runtimes became independent entrants
for the same inclusion slots.*

The three crates share one version and are released together: `wasmrt` (CLI), `wasmrt-core` (library),
`wasmrt-capi` (C ABI).

## [Unreleased]

### Added

- **WASI preview 1 is complete, and preview 0 has its own layouts** (W18; contract v54, `interop-wasi.md`). Each
  answer below was measured against wasmtime 51 and matches it, except where noted:
  - `poll_oneoff`: clocks, files, the standard streams and sockets. A bad fd fails the call with `BADF`, and a wild
    event slot is `FAULT` before any wait.
  - `fd_filestat_set_times` and `path_filestat_set_times`.
  - `fd_fdstat_set_rights`: rights only narrow, and the narrowed fd is held to them. wasmtime answers `NOTSUP`.
  - `fd_allocate` and `proc_raise`: `NOTSUP`. A signal past 30 is `INVAL`, where wasmtime traps.
  - `clock_time_get` / `clock_res_get` by clock id: the monotonic clock is now really monotonic (it read the wall
    clock), and the CPU-time clocks are `BADF`.
  - Sockets on listeners the host opened: `sock_accept`, `sock_recv`, `sock_send`, `sock_shutdown`, and
    `fd_read` / `fd_write` / `fd_fdstat_*` on them. The CLI flag is `--tcplisten <addr>`, the API is
    `WasiCtx::preopen_listener` / `with_listener`, and the C ABI's is `wasmrt_wasi_config_tcplisten(config, addr,
    &port)`, which binds when it is called and reports the port (`:0` asks for a free one). A listener comes after
    the preopened directories, so a libc still finds those. A guest can accept connections and talk on them, never
    connect out.
  - Preview 0: a guest importing `wasi_unstable` gets preview 0's `fd_seek` whence order, 56-byte `filestat` and
    56-byte clock subscription. Before this it got preview 1's layouts, and a `filestat` overran its buffer by
    8 bytes. With the same guest, the output is byte-identical to wasmtime's `-S preview0`, and a test now runs a
    preview 0 guest built by `rustc` (`tests/wasi-p0/`).
  - `WasiCtx::close_fds()`: closes every fd the guest holds. The CLI calls it before exiting, so a connection the
    guest left open closes cleanly rather than being reset on Windows.
  - New errno constants: `AGAIN`, `NOTCONN`, `NOTSOCK` and `NOTSUP`. `fs::fstflags` names the set-times flags.
- **`LoadError::report()`, `module::decode_report()` and `validate::failure_report()`** (letter C71, C1, found by
  rsxtk on 5.1.2): a refusal with where it is, in the CLI's words: `decode failed at offset 13: unexpected
  end-of-file`, `invalid module at offset 33 (function 0): type mismatch: expected i32, found i64`. An embedder
  printing the error alone had no offset or function to look for. `Display` is unchanged; the CLI now uses these
  three, and prints what it printed before.
- **A virtual directory: an in-memory tree a guest gets as a preopen** (W19 step 3, phase 1). This is for hosts
  with no files to give, like a browser, or ones that would rather not give their own, like a test. The API is
  `wasi::vfs::VirtualDir` plus `WasiCtx::preopen_virtual` and `with_virtual_preopen`, and nothing existing changed.
  - **The same rules as a host directory.** Every call runs its checks in the same order and returns the same
    errno. The path walk is the same, and `..` cannot climb above the directory fd it starts from.
  - **Checked against a real directory.** A test runs one guest's 122 calls and checks on a host directory and on a
    virtual one, and requires the same answer to each.
  - **Shared between guests.** Clones of one `VirtualDir` share the tree. The embedder uses its handle to put
    files in and take them out (`write_file`, `read_file`, `create_dir_all`, `remove`, `entries`).
  - **What it lacks.** No symbolic links: `path_symlink` answers `NOTSUP` and `path_readlink` answers `INVAL`. Hard
    links to files are supported. A rename or link between a virtual and a host directory is `XDEV`.
  - **Bounded memory.** A tree holds at most 256 MiB unless the embedder sets a limit. File contents, names and
    128 bytes per entry all count, and a write past the limit stores what fits, then answers `NOSPC`.
  - **An open file outlives its name.** A file or directory an fd holds stays readable after it is unlinked,
    until that fd closes.
- **The experimental browser runner (`wasmrt-web`) gives every WASI guest the runner's tree as `/`** (W19). What
  one guest writes, the next reads. JavaScript fills and reads the tree with `fs.put`, `get`, `text`, `mkdir`,
  `remove` and `list` (the `wr_fs_*` exports), and the page has a drop zone and download links.
  - **Checked against the CLI.** `scripts/web-check.ts` builds a Rust guest that uses `std::fs`
    (`tests/wasi-fs/fs_guest.rs`) and runs it three ways: in the runner (Bun), in headless Edge, and on the CLI with
    a host directory as `/`. All three print the same output and leave the same files.
  - **Size.** The runner is 645,881 B, up from 600,896 B.

### Fixed

- **A running frame's operand stack the host cannot grow fails the call instead of aborting** (C71, H5). Past its
  first slots a frame's stack grew by `Vec::push`, which aborts the process when the host cannot give the memory,
  within any `--max-memory` (rsxtk: 16,000 frames of 2,000 values under `ulimit -v`). A frame is now reserved
  whole when the function is entered, its size known from the function's code, fallibly, and nothing grows while
  it runs; a refusal is "call stack exhausted", as a frame the host cannot give is since 5.1.2. A frame waiting on
  a call is charged its slots against `--max-memory`, as before.
- **A wild result pointer is `FAULT` before any I/O** (C71, C2). `fd_write` to stdout whose `nwritten` lay outside
  memory wrote its bytes and then returned `FAULT`, so a guest that retried wrote twice. The count's slot is now
  checked with the iovecs, before anything is written or read, in `fd_write`, `fd_pwrite`, `fd_read`, `fd_pread` and
  the stdin reads; likewise `fd_seek`'s offset slot before the seek, and `path_open`'s fd slot before anything is
  opened, created or truncated (it left an fd in the table the guest never learned). A wild iovec in an in-memory
  stdin read is now `FAULT` before anything is consumed.

### Changed

- **Every function runs on a register machine, about twice as fast** (W16 item 6). A function is translated at
  its first call into operations on slots (its locals and one per operand-stack height) instead of pushing and
  popping a stack. It covers the whole language: control flow, calls of every kind and tail calls, exceptions
  (both encodings) and the `br_on_*` branches have their own operations; every other instruction runs through
  one shared implementation, with direct paths for the GC field accesses. The stack interpreter it replaced is
  removed. Results, traps, trap offsets, the iteration budget, the call-depth cap and the frame memory charge are
  unchanged. Measured against 5.1.2 (CPU time, best of 7 or 9, win-x64): `sum` 2.8x, a load/store loop 2.4x,
  `fib` 2.5x, two Rust programs 1.9x, a GC field loop 1.3x, a SIMD loop level; the CLI is 3% larger. A
  hand-built module that was never validated now traps "instruction not executed in this release" at a function
  whose code validation would refuse, at its first call. Checked: the spec suite (64,603 / 0 / 0) and
  `scripts/exec-diff.ts`, which runs generated modules on this build and on another (5.1.2: 0 differences over
  2,323 calls).
- **`wasmrt-core` declares `(MIT OR Apache-2.0) AND Apache-2.0`** (C71, C3): its two wabt-derived data files,
  `tables.rs` (shipped) and `definitions.rs` (tests), are Apache-2.0 only, as `NOTICE` said; `MIT OR Apache-2.0`
  alone offered them under MIT, and a licence tool that reads only the declaration could not see it. The other
  crates are unchanged.

## [5.1.2] — 2026-12-17 — host allocations a guest can drive are bounded or refused

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A patch release of fixes: what a guest could make the host allocate, outside every budget, is now bounded or
refused with a named error instead of aborting the process (letter C66's H3 and H4, and the same class found in
review). The public API is unchanged; the spec testsuite passes 64,603 / 0 / 0 over 288 files on both platforms
above, no module changes verdict in the behaviour corpus or over wasmtk's corpus, and 5.1.1's integration tests
pass against this release (99 / 0 on win-x64, 101 / 0 on linux-x64). The binaries are 0.3-0.5% larger; speed is
unchanged.

### Fixed

- **A table the host cannot allocate no longer aborts the process** (letter C66, H3, found by rsxtk on 5.1.1). 5.1.0
  made memories fallible but not tables: with ceilings above what the host has free, `table.grow` now returns -1
  and instantiating the table fails with `TableLimitExceeded`; both aborted with "memory allocation of … failed".
- **A call frame the host cannot allocate traps instead of aborting** (C66, H3). A frame's locals, and the first
  capacity of its operand stack and labels, are reserved fallibly; the call fails with "call stack exhausted", as
  one past the budget does. Past that first capacity, a running frame's operand stack still grows infallibly: its
  own validated code bounds it.
- **`fd_write` / `fd_pwrite` to a file no longer gathers every iovec into one host buffer** (C66, H4). That buffer
  was outside every budget: a one-page guest passing 100,000 iovecs of 1 MiB made the host ask for 100 GiB and
  abort. Small iovecs now go out together through one 64 KiB buffer, and a large one straight from guest memory, so
  neither the host's memory nor its number of writes grows with the iovec count (16 M one-byte iovecs: 44 s on
  5.1.1's per-iovec path in review, 0.35 s now). A wild iovec anywhere in the list is still `FAULT` with nothing
  written; a short write ends the call with the count so far, as `writev` does.
- **`fd_read` / `fd_pread` on a file no longer holds a host buffer per iovec** (review). Each iovec had its own,
  all kept to the end of the call, so N iovecs over one guest buffer held N times it. Reads now take the same
  bounded path as writes, and every iovec is checked before anything is read.
- **A write to stdout or stderr is a few host writes, not one per iovec** (review). stderr is unbuffered, so each
  iovec was a host write. Small iovecs now go out together. A wild iovec anywhere is now `FAULT` with nothing
  written; before, the iovecs ahead of it were written first.
- **A GC array or `random_get` the host cannot allocate no longer aborts the process** (review, the class of C66
  H3). `array.new`, `array.new_default`, `array.new_data`, `array.new_elem` and `array.new_fixed` reserve fallibly
  and fail with `GcHeapExhausted`; `random_get` fills guest memory directly, with no host buffer of its own.
- **A guest path longer than 128 KiB is `NAMETOOLONG` before it is copied** (review). Its length was the guest's:
  a 900 MB path cost the host about 6 GB outside `--max-memory`, by its copy and its split into components, and a
  smaller host aborted. No host accepts a path that long (Windows takes 32,767 UTF-16 units), so no path that
  could open is refused. Applies to every `path_*` call and to a symlink's target.

### Documented

- **A table entry's 8 bytes against `--max-memory` are a fixed cost agreed with wazmrt** (contract v43; v53 says it is notional). wasmrt
  stores an entry in 16, so a very large table holds up to twice what it is charged; with deep call stacks on top,
  an instance can hold about 3 × `--max-memory`.
- **The `Linker` example in the API docs is a whole program, run as a test**: it was marked `ignore` and did not
  compile.

## [5.1.1] — 2026-12-17 — the release script checks its package list

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A patch release with no change to the crates' code: the three crates are 5.1.0's, with the version moved. The
public API and every result are unchanged: the spec testsuite passes 64,603 / 0 / 0 over 288 files on both platforms
above, no module changes verdict in the behaviour corpus or over wasmtk's corpus, 5.1.0's integration tests pass
against this release (99 / 0 on win-x64, 101 / 0 on linux-x64), and the built binaries are the same size as 5.1.0's.

### Changed

- **The release script checks its package list against the workspace** (repository tooling, not shipped): the
  workspace packages whose `Cargo.lock` version lines a bump moves are compared with `cargo metadata`, so a new
  package, or one left at the old version, is refused by name before anything is pushed. 5.1.0's first bump was
  refused late, at release time, because the list was typed by hand and missed `wasmrt-web`.

## [5.1.0] — 2026-12-17 — a faster interpreter, `--preload`, and output that cannot be written fails the run

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A minor release. The interpreter runs hot loops 14–35% faster; `--preload NAME=PATH` links one module's exports
into another, as `wasmtime run --preload` does; output that cannot be written, a `proc_exit` status outside 0 to 125,
and a `proc_exit` in a start function now give the run's true status; and four of rsxtk's findings are fixed (a
directory fd re-pointed out of its preopen, and three ways a guest could exhaust the host's memory). Additions only
to the public API (`surface.ts`): no module that 5.0.3 accepted is refused (the behaviour corpus and wasmtk's corpus),
the spec testsuite passes 64,603 / 0 / 0 over 288 files on both platforms above, and 5.0.3's integration tests pass
against this release (90 / 0). The repository also holds `wasmrt-web`, an experimental lean runner for JavaScript
hosts; it is not published.

### Added

- **`WasiCtx::with_stdout_writer` / `with_stderr_writer`**: send a guest's fd 1 / fd 2 to the embedder's own writer,
  whose errors go back to the guest as its errno. The CLI uses them to notice output that could not be written.
  The writer is a `wasi::OutputWriter`: `Send`, `Sync` and unwind-safe, so `WasiCtx` stays all four.
- **`wasi::errno::PIPE`** (64): a write whose reader is gone now reports it, where it reported `IO`.
- **`--preload NAME=PATH`** (contract v51; letter C68): instantiate a module before the main one; the main module
  imports its exports from `NAME`, as `wasmtime run --preload` does. Repeatable, linked in order. Each preload is
  pin-gated and validated like the main module, and in a WASI run WASI answers its other imports. A host flag, so
  it is an error after the guest's first argument.
- **`Instance::from_store`**: wrap a store and one of its instances, so `Instance`'s methods work over a store that
  also holds the modules it imports from.

### Security

- **A WASI directory fd can no longer be re-pointed out of its preopen by a rename** (letter C66, S1, found by
  rsxtk's review). A directory fd holds a host path, and its containment was checked against that same path. With a
  writable preopen that already held a link to the outside (a checked-in symlink, or a junction on Windows), a guest
  could open `d`, rename `d` away, rename the link onto `d`, and then open, read and write outside the preopen
  through the fd. No link creation and no second process were needed. Every directory fd is now contained against the
  canonical root of the preopen it was opened beneath, at every path call and in `fd_readdir` / `fd_filestat_get`;
  the re-pointed fd is refused with `NOTCAPABLE`. The public API is unchanged.

### Fixed

- **The memory held by guest call frames is bounded** (letter C66, H2; contract v50). The frames waiting on calls
  (each one's locals and operand stack, and the arguments it passes) are charged against `max_memory_bytes`, and a
  call past it traps with `CallStackExhausted`, as wasmtime's fixed stack does. Before, only `max_call_depth` bounded
  them: a 200-byte module with 49,990 locals held 6.5 GB at depth 16,383, and one pushing a million values before
  each call held 7.7 GB at the default depth of 512, aborting a host that could not give it. Calls cost no measurable
  time more.
- **Output that could not be written fails the run** (contract v47, §2.3). A closed stdout (`>&-`) or a pipe whose
  reader is gone (`| head -1`) exited 0 and said nothing, whether the output was the CLI's own or a WASI guest's.
  The run now exits 1 and names the reason on stderr ("stdout is closed or not open for writing", "stdout lost its
  reader"); a run that had already failed keeps its own status. One case cannot be seen (contract v52): on Linux and other unix a
  stdout or stderr closed *before* wasmrt starts is given `/dev/null` by Rust's start-up, so that output is
  discarded and the run exits 0, as in wasmtime; `--help` and the README say so. Telling it apart from a `/dev/null`
  a launcher gives on purpose (Python's `subprocess.DEVNULL`) is not possible after start-up without failing healthy
  runs. On Windows it is detected. wasmtime 51 exits 0 in both cases: the contract is
  stricter by design.
- **A `proc_exit` status outside 0 to 125 is an error, as in wasmtime** (contract v49; owner: "I want the
  proc_exit(256) to align with wasmtime"). The CLI exits 1 and names it on stderr; `proc_exit(256)` exited 0
  before (`n & 0xff`), so a failing guest looked successful. 0 to 125 are unchanged.
- **A `proc_exit` in a WASI command's start function is the run's status** (wazmrt's finding, letter C64). It
  reported "instantiation failed" and exited 1; `proc_exit(7)` there now exits 7, as in wasmtime.
- **A memory the host cannot allocate no longer aborts the process** (letter C66, H1). With a byte budget above
  what the host has free, `memory.grow` now returns -1 and instantiation fails with `MemoryLimitExceeded`; both
  aborted with "memory allocation of … failed" before.
- **`fd_read` on a file checks each iovec against guest memory before allocating for it** (C66, H1). A 4 GiB
  iovec from a one-page guest allocated 4 GiB (aborting a host that could not), read the file, and reported
  success. It is now `FAULT`, and nothing is read.

### Changed

- **The interpreter is faster** (letter C65 from rsxtk; design `cmem/design-w16-interpreter-speed.md`). Measured
  on the `wasmrt` CLI, win-x64, process CPU time, median of 9 interleaved runs, against 5.0.3: a `sum` loop −26%, a
  load/store loop −35%, a Rust sort + hash map −31%, a GC struct loop −14%, Rust `fib(27)` level. From four
  changes: `wasmrt-core` is built at opt-level 3 in this repository's release profile (an embedder already built it
  with its own profile); memory loads and stores run in the hot dispatch; a branch that carries no values only cuts
  the stack; and `local.get` followed by `local.get` or a constant and a non-trapping i32/i64 arithmetic or compare
  op (and optionally `local.set` or `br_if`) runs as one superinstruction. Trap offsets and the iteration budget's
  back-edge count are unchanged, and pinned by tests.
- **Builds from this repository are larger**, mostly for that speed (owner, 2026-12-04: "opt-level 3 does that for
  sure for a minor cost in size"); the CLI also carries `--preload` and the output checks. win-x64: `wasmrt` 1,046,528
  → 1,238,528 bytes (+18.3%), `wasmrt_capi.dll` 685,056 → 804,352 (+17.4%); linux-x64: `wasmrt` 1,119,632 → 1,297,992
  (+15.9%), `libwasmrt_capi.so` 740,592 → 851,832 (+15.0%). Re-measured at release on win-x64 (wall time, median of
  9 interleaved runs against 5.0.3): a `sum` loop −28%, a Rust `fib(30)` −16%.

## [5.0.3] — 2026-12-04 — smaller builds: the 64-byte function alignment dropped

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A patch release with no code change: builds from this repository drop 5.0.0's 64-byte function alignment, which
5.0.2's faster dispatch made unnecessary. The public API and every result are unchanged: the spec testsuite passes
64,603 / 0 / 0 over 288 files on both platforms above, no module changes verdict in the behaviour corpus or over
wasmtk's corpus, and 5.0.2's integration tests pass against this release (90 / 0).

### Changed

- **Builds from this repository no longer align every function to 64 bytes** (5.0.0's flag): since 5.0.2's faster
  dispatch it bought no speed. Measured with and without (process CPU time, median of 9 interleaved runs): win-x64
  level (every loop within ±3.4%), linux-x64 level or faster (a load/store loop 12%, a struct loop 7%). Size: `wasmrt`
  1,084,928 → 1,046,528 bytes (−3.5%), `wasmrt_capi` 713,216 → 685,056 (−3.9%), win-x64; on linux-x64 the CLI
  1,161,424 → 1,119,632 and the `.so` 772,272 → 740,592. A `cargo install` from crates.io never had the flag.

## [5.0.2] — 2026-12-04 — GC fields at their declared widths, faster interpretation, "unknown type" where wasm-tools reports it

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A patch release. The public API is unchanged and nothing a guest can observe changes, except that
`--max-gc-bytes` now counts the bytes the fields hold. Measured against 5.0.1 built today the same
way: no module changes verdict in the behaviour corpus or over wasmtk's corpus, the spec testsuite
passes 64,603 / 0 / 0 over 288 files on both platforms above, and 5.0.1's integration tests pass
against this release (90 / 0). Sizes and speed are below.

### Changed

- **GC fields and elements are stored at their declared widths** (W15): an `i8` element takes 1 byte, an
  `i16` 2, an `i32` or `f32` 4, an `i64`, `f64` or reference 8, a `v128` 16, where every one took 16 before.
  So `--max-gc-bytes` (`ResourceLimits::max_gc_bytes`, `wasmrt_config_set_max_gc_bytes`) now bounds what the
  fields hold: an `i8` array of a million elements takes 1 MB, not 16. Each object also takes a fixed host
  record of about 24-40 bytes outside the charge (8 is charged for it); `max_gc_objects` bounds the count.
  Nothing a guest can observe changes: the spec suite and every test give the same results.
- **Faster interpretation** (W14): the operations that dominate real code (locals, constants, integer arithmetic
  and comparisons, `block` / `loop` / `end` / `br` / `br_if`, memory loads and stores, GC field and element
  access) are dispatched by a small first match that does the whole job, ahead of the general one. Measured on
  win-x64 against 5.0.1 (process CPU time, median of 9 interleaved runs): a tight integer loop 22% faster, a
  load/store loop 25%, a struct get/set loop 14%, an array get/set loop 15%; call-bound code (`fib`) unchanged.
  The hot loop's speed no longer depends on where the compiler places the code: built without the 64-byte function
  alignment, or with 16-byte, it runs within 1-5% of the default build (5.0.1's code moved 9-13%).
- **Size:** `wasmrt` 1,072,640 → 1,084,928 bytes (+1.1%), `wasmrt_capi` 701,440 → 713,216 (+1.7%), win-x64: W15's
  storage code and the wide-host index, and W14's first match (about 4 KB).

### Fixed

- **"unknown type N" is reported where wasm-tools reports it**: at the start of the global, import, table,
  element segment or local group that names the missing type, not at the type byte inside it; and in code,
  a `block`, `if`, `try_table` or typed `select` whose result names a missing type now gives wasm-tools'
  words, "unknown type N: type index out of bounds".
- **The built CLI and C-ABI library name no path of the build machine**: the standard library's panic
  locations read `/rustc/<commit>/library/...`, and a gate step refuses a build where they do not. The flag that
  does it is nightly-only, so a build from a checkout needs the pinned nightly (`rust-toolchain.toml`, as before);
  the published crates still build with stable Rust 1.100 or later (README, Building from source).

## [5.0.1] — 2026-12-02 — the 5.0.0 review's notes: type indexes and hand-built modules held to the same limits

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A patch release of the notes the 5.0.0 review left below its severity floor. The public API is
unchanged. One stricter rule is the release owner's call to ship as a patch: a `Module` built in
code — or from `.wat` text — with more than 100 memories or a subtype chain deeper than 63 is now
refused by `validate`, as a decoded one already was in 5.0.0. Measured against 5.0.0 built today
the same way: no module changes verdict in the behaviour corpus or over wasmtk's corpus, the spec
testsuite passes 64,603 / 0 / 0 over 288 files on both platforms above, and 5.0.0's integration
tests pass against this release (90 / 0). The CLI is 1,072,640 bytes (5.0.0: 1,072,128, +512) and
the C ABI library 701,440 bytes (699,904, +1,536): the new checks. Speed is unchanged within the
run-to-run spread: cold start of a 48 KB module 1.70–1.71 ms (5.0.0: 1.74–1.77 ms), steady
419–456 Mops/s (432–445).

### Changed

- **A type index past 1,048,575 is refused where it is read, in wasm-tools' words.** wasm-tools holds a
  type index in 20 bits, so a larger one — in a value type, a supertype, a `describes` or a `descriptor` —
  is refused as "type index greater than implementation limits", at the byte after the index, before
  any question about the type it names. wasmrt refused the same modules as "index outside the decoded
  space", "unknown type N", "supertypes must be defined before subtypes" or "forward describes
  reference". The same modules are refused. The exact form `(ref (exact N))` keeps wasmrt's words:
  wasm-tools words it differently in each place it appears.
- **A `Module` built in code is held to the memory count and the subtype depth** (`validate`), with the
  decoder's errors (`ValidateError::Decode`). Until now only a decoded module was; the `.wat` builder
  and an embedder that fills a `Module` itself skipped both.
- **The licence ledger each crate ships (`third_party/LICENSES.md`) names more of what wasmrt takes
  from wasmparser**: the rec-group sentences of `canonical.rs` and their order, and the two limit values
  `MAX_WASM_MEMORIES` (100) and `MAX_WASM_SUBTYPING_DEPTH` (63). The crate documentation says the
  "Ported from wazmrt" headers mark the project owner's own code.

### Fixed

- **The API documentation builds without a warning**: twelve links to private or missing items
  were unlinked, and the local gate now builds the docs with warnings as errors.

## [5.0.0] — 2026-12-02 — one byte budget, a GC byte ceiling, wasmtime's limits, type refusals at decode

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

A major release: `ResourceLimits` gains a public field and `DecodeError` two variants, and a module
near the new limits can be refused where 4.1.0 ran it (the Breaking Changes table in the README says
how to migrate). Measured against 4.1.0 built today the same way: in the behaviour corpus and over
wasmtk's corpus (30,023 accepted pairs) no module changes verdict in either direction, the spec
testsuite passes 64,603 / 0 / 0 over 288 files on both platforms above, and 4.1.0's integration
tests pass against this release. The CLI is 1,071,616 bytes (4.1.0: 1,031,168, +3.9%) and the C ABI
DLL 699,904 bytes (669,696, +4.5%), nearly all of it the 64-byte function alignment below. The cold
start on the 48 KB benchmark module is 2.09–2.27 ms (4.1.0: 2.12–2.27), unchanged within noise, and
the steady loop 343–366 Mops/s (335–351), about 4% faster. Three A/B rounds in one session; compare
within a pair.

### Changed

- ⚠️ **Breaking: memories and tables share ONE byte budget** (letter H47, agreed with wazmrt for
  the contract). `--max-memory` (`ResourceLimits::max_memory_bytes`) now bounds an instance's
  memory bytes PLUS 8 bytes for every table entry, at instantiation and at every `memory.grow` /
  `table.grow`; until now it counted memories only. 8 bytes is one pointer, the number fixed in the
  contract (`TABLE_ENTRY_BYTES`), whatever either runtime stores. `--max-table-elems` stays as an
  extra ceiling on the entries alone. Only a module near both ceilings sees the difference: under
  the defaults (1 GiB; 2^27 entries) the two now share one GiB. A module whose declared memories
  and tables together pass the budget is refused at instantiation ("table exceeds the instance
  budget"). The budget keeps running totals, so a grow costs the same however many memories and
  tables the instance defines (it used to sum them on every grow). An embedder's own resize through
  `Store::memory_mut` is not counted against it; 4.1.0 counted it at the guest's next grow.
- ⚠️ **Breaking: two more of wasmtime's implementation limits** (letter C62, agreed with wazmrt
  for the contract). A module is refused at decode if it has more than 100 memories, imports
  included ("memories count exceeds limit of 100"), or a type whose supertype chain is deeper than
  63 ("sub type hierarchy too deep: found depth 64, cannot exceed depth 63"). The words and byte
  offsets are wasmtime's. 3.0.0 left both out as unneeded, and the measurements behind that missed
  the costly shapes. A module of 3,000,000 empty memories (6 MB) took 445 MB to instantiate. A
  2.4 MB chain of 100,000 subtypes took 21 s to validate, because each subtype check walks the
  chain. Both are now refused in milliseconds. **Rust API:** `DecodeError` gains the variant
  `SubtypeTooDeep { depth }`.
- **A refused supertype is now refused at decode, in wasm-tools' words** (as wazmrt does, letter
  C62). A final supertype, a subtype that does not match its supertype, a forward `describes`, and
  the four custom-descriptors link rules were refused by the validator as `invalid module: SubType`
  (or `InvalidDescriptor`), with no offset. They are now refused at the type's rec group, at
  wasm-tools' offset, with its message ("sub type cannot have a final super type", "sub type must
  match super type", "forward describes reference", "supertype of descriptor does not match", …),
  and in its order: a rec group is checked member by member, so a final supertype in one member is
  named before a too-deep chain in a later one. So are the rest of a rec group's type rules: a type
  index past the end of its rec group ("unknown type N: type index out of bounds", refused late as
  `UndefinedType` or `InvalidDescriptor` before), and a descriptor link that is on a non-struct or
  does not link back ("descriptor with no matching describes", …). The same modules are refused as
  before. Two differences stay, each a module the spec testsuite's `descriptors.wast` asserts valid
  and wasm-tools 1.263 refuses: a subtype that gains a descriptor its supertype lacks, and a
  descriptor whose finality differs from the type it describes. **Rust API:**
  `DecodeError` gains the variant `BadSubtype(&'static str)`.

- **Builds from this repository align every function to 64 bytes** on x86-64 Windows and Linux
  (`.cargo/config.toml`). The interpreter's speed had moved by up to ±5% with unrelated code changes,
  depending on where the hot loop landed; aligned, it no longer does, and it is faster: a compute-bound
  `sum` loop runs 11% faster through the CLI. The binaries are 3.6% (CLI) and 4.0% (C ABI DLL) larger.
  `cargo install` does not read the repository's configuration, so a build from crates.io is unchanged.
  This also explains the 2–6% that lazy per-function decode (4.0.0) seemed to cost: it was placement,
  not the decode.

### Added

- **A GC ceiling in bytes: `--max-gc-bytes <size>`** (`ResourceLimits::max_gc_bytes`, the C ABI's
  `wasmrt_config_set_max_gc_bytes`; letter H47). It bounds the NOTIONAL bytes of a store's GC
  objects — 8 per object plus each field's or element's declared width (i8 1, i16 2, i32 / f32 4,
  i64 / f64 8, v128 16, a reference 8; `GC_HEADER_BYTES`, `gc_storage_bytes`) — the size both
  runtimes charge, whatever each stores. Default 256 MiB. A separate ceiling from `--max-memory`,
  beside the object count (`max_gc_objects`), which stays. ⚠️ It counts every GC object a store
  EVER makes, not those alive at once: wasmrt frees no GC object, and will not grow a collector
  (letter H47: a language that needs collection brings its own, in linear memory). A long-running
  guest that keeps making `struct.new` / `array.new` objects reaches it even if it drops them.

### Fixed

- **A guest-sized GC array no longer allocates before it is checked.** `array.new` and
  `array.new_default` built their element vector, sized by the guest, before the object ceiling
  was consulted, so one instruction with length 2^30 asked the host for 16 GiB. The new byte
  ceiling is checked first: refused with `GC heap exhausted`, nothing allocated.

## [4.1.0] — 2026-11-30 — a WASI guest reads its stdin; growth ceilings summed per instance

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

Measured against 4.0.0 built today the same way: in the behaviour corpus and over wasmtk's corpus
(30,023 accepted pairs) no module changes verdict in either direction, the spec testsuite passes
64,603 / 0 / 0 over 288 files on both platforms above, and 4.0.0's integration tests pass against
this release. The CLI is 1,031,168 bytes (4.0.0: 1,025,536, +0.5%) and the C ABI DLL 669,696 bytes
(661,504, +1.2%). The cold start on the 48 KB benchmark module is 2.10–2.16 ms (4.0.0: 2.14–2.18)
and the steady loop 397–431 Mops/s (390–407): unchanged within noise. Three A/B rounds in one
session; compare within a pair.

Both changes came from rsxtk's port to `wasmrt-core` (letters C56 and C57). Nothing is removed or
changed in the API: one function is added.

### Added

- **A WASI guest can read the process's stdin** (letter C56, from rsxtk). `WasiCtx::inherit_stdin()`
  makes each `fd_read` on fd 0 read the host's stdin on demand, straight into the guest's buffer, so
  an interactive program gets a line as it is typed and a pipe's bytes as they arrive (end of file
  when the host's stdin ends). `wasmrt wasi` turns it on, as wasmtime and wazmrt give a command its
  stdin: `echo hi | wasmrt wasi echo.wasm` printed nothing and now prints `hi`. A library embedder
  still decides: without the call a guest's stdin is empty, or what `with_stdin` gave it.

### Fixed

- **`memory.grow` and `table.grow` now count all of an instance's memories, or tables, against
  the ceiling** (letter C57, from rsxtk). `--max-memory` and `--max-table-elems`
  (`ResourceLimits::max_memory_bytes` / `max_table_elems`) are totals per instance, and
  instantiation summed them, but growth compared one memory or table with the whole ceiling: a
  module with two memories grew both to 601 pages (75 MiB) under `--max-memory 64M`. Now refused
  (`-1`). A memory or table imported from another instance counts against the instance that defined
  it. (wasmtime's own `max-memory-size` is per memory; rsxtk sums it with a limiter of its own.)
- **C ABI: `wasmrt_wasi_config_inherit_stdin` works.** It was accepted and ignored, so a guest's
  stdin stayed empty; it now gives the guest the process's stdin, as above.

## [4.0.0] — 2026-11-30 — functions decoded on first call, a 32-byte instruction, faster and leaner

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

Measured against 3.0.0 built today the same way: in the behaviour corpus and over wasmtk's corpus
(30,023 accepted pairs) no module changes verdict in either direction, the spec testsuite passes
64,603 / 0 / 0 over 288 files on both platforms above, and 3.0.0's integration tests pass against
this release. The CLI is 1,025,536 bytes (3.0.0: 915,968, +12.0%) and the C ABI DLL 661,504 bytes
(583,680, +13.3%): building for speed as well as size (below) measured +11.2% and +11.1% on its
own, and the rest came with this release's other changes. The cold start on the 48 KB benchmark
module is 1.80–1.81 ms (3.0.0: 2.50–2.59) and the steady loop 322–404 Mops/s (271–283); a 105-byte
module's cold start is within noise (5.1–6.3 µs against 4.3–7.5). These are three A/B rounds in one
session; compare within a pair.

**A breaking release** for the Rust API only: a decoded instruction is 32 bytes with its large
immediates boxed, and a module keeps each function body's bytes (`Code::body`) where it kept the
decoded instructions (`Code::ir`). The C ABI's functions and every module's verdict are unchanged;
refusals gain wasmtime's offsets and words (below). See Breaking Changes in the README (two rows).

### Changed

- **Built for speed as well as size: `opt-level = "s"`** (was `"z"`; owner's decision). Measured on
  win-x64, three A/B rounds: the steady loop 211–245 → 298–357 Mops/s, the 48 KB module's cold
  start 3.0–3.4 → 2.7–3.1 ms; the CLI 915,968 → 1,018,368 bytes (+11.2%), the C ABI DLL 583,680 →
  648,704 bytes (+11.1%).
- **C ABI: using the linker from a host callback is now documented and tested as sound** — even the
  linker an instance is being made from, from its start function (defining into it, redefining,
  deleting it). `wasmrt_linker_instantiate` borrows the linker only to resolve the imports, and
  that borrow ends before any guest code runs; a test run under Miri proves it. No behaviour
  changed.
- **Every module-level refusal now carries wasmtime's offset, and nearly all its words.** A
  memory's or table's limits, a page size, a shared memory without a maximum, a constant expression
  (each non-constant instruction by wasmparser's name for it, and the value it leaves checked at its
  `end`), an element's function, a duplicate export, the start function and a data segment's memory
  were all refused with no offset at all. Each is now reported where wasmtime reports it. One
  refusal still has no sentence: an element segment whose type does not match its table's is
  reported at the right offset as `TypeMismatch`, because wasmtime's sentence names the two types in
  a spelling wasmrt has not matched for every reference type. The module-level
  checks run in wasmtime's order too: tables, memories, tags, globals, exports, start, elements,
  then the function bodies, then the data segments. A type index past the type section, inside a
  type, is "unknown type N", reported at its rec group.
- **Words and order for five body refusals, as wasmtime gives them:** `ref.eq`'s operand ("expected
  ref but found i64", "expected a type but nothing on stack"), `br_on_non_null` to a label without
  a reference, `call_ref` naming no type ("unknown type N"), an `if` whose block type names no type
  (now checked before its condition), and a memarg flag above `0x40` ("malformed memop: reserved
  flags bits set").
- Measured on 4,000 seeded one-byte corruptions against wasm-tools 1.263:
  - refusals with the same offset and words went from 3,156 to 3,341;
  - offset differences went from 234 to 56;
  - wording-only differences went from 9 to 2.

  What remains:
  - **39:** wasmtime's limit of 100 memories, which wasmrt does not adopt.
  - **16:** proposals wasmtime does not implement, enabled only by `--features all`:
    stack-switching (the 2 wording differences among them), shared-everything-threads, and the
    memarg bits of acquire-release atomics and multibyte array access.
  - **3:** an invalid entry followed by a malformed byte later in the file. wasmtime validates each
    entry as it reads it. wasmrt reads the whole structure before validating, because only
    validation knows the features.

- **Calls no longer look up the callee's type.** Every `call`, `call_indirect` and `call_ref`
  scanned the module's imports and copied the callee's type, two allocations for a function with
  parameters and results. Each instance now keeps every function's parameter and result counts.
  Measured on win-x64, three rounds: `fib(30)` 0.45–0.47 s → 0.25–0.32 s through `call`, and
  0.66–0.68 s → 0.26 s through `call_indirect`.
- **Leaner per-function state.** A function's prepared body no longer holds a copy of its type,
  and its tables are boxed slices. 1M empty functions: peak memory 321–326 → 253–257 MB, 0.60–0.64
  → 0.53 s.
- **Element segments hold no copy of their items.** A segment of function indices is read from the
  module when `table.init`, `array.new_elem` or `array.init_elem` uses it. Each item had been held
  as a 16-byte value for the instance's life, even for segments already applied or dropped. An
  active segment's evaluated items are now freed once applied, and a declarative segment's are
  discarded. One passive segment of 5M functions: peak memory 104–105 → 28 MB.
- ⚠️ **Breaking (Rust API): a decoded instruction is 32 bytes, half its old 64.** `Imm` is 24 bytes
  (was 48): its large, rare payloads are boxed (a SIMD or atomic op, `br_table`'s labels,
  `try_table`'s clauses, a cast branch, now `opcode::BrCast`), a typed `select`'s types are a boxed
  slice, and `MemArg::alignment` is a `u8`. `Instr::imm_at` became a one-byte `imm_delta`, with an
  `imm_at()` method for the offset, and `imm_len` a saturating `u8`; see Breaking Changes in the
  README. At 40 bytes, a first attempt, the steady loop measured 4–8% slower than at 64, so the
  position fields were narrowed to make it 32, a power of two again.

  Measured on win-x64 against the build before:
  - a 2M-instruction body peaks at 73 MB instead of 137 MB, and validates in 0.12–0.16 s instead of
    0.17–0.20 s;
  - 1M functions peak at 226 MB instead of 250–252 MB;
  - the 48 KB module's cold start is 2.52–2.70 ms instead of 2.57–2.89 ms (ten rounds);
  - the steady loop is unchanged (`sum(5e7)` 311–335 against 309–343 Mops/s), and so are a SIMD
    loop and `fib(30)`.
- ⚠️ **Breaking (Rust API): a function is decoded on its first call, not at load.** A module keeps
  each body's bytes, `Code::body`, instead of its decoded instructions (the `Code::ir` field is
  gone; `Code::decode_ir()` decodes them), and an instance decodes a function, and works out its
  control flow, the first time it is called. A decoded instruction takes about ten times the room of
  its encoding, and a large module seldom runs most of its functions. Loading still reads and checks
  every body in full, so a malformed or invalid module is refused exactly as before; only the
  decoded lists are no longer kept. See Breaking Changes in the README. Measured on win-x64 against
  the build before, peak memory (three rounds each):
  - wasmrt's own CLI built for wasip1 (360,178 instructions), run by wasmrt: `--version` 9.2–9.3 MiB
    instead of 20.6–20.9; running a `.wast` script 16.3 instead of 22.7–22.8; running another
    module inside it 17.5–17.6 instead of 26.5–26.6;
  - type-checking wabt's `libwabt.wasm` (238,447 instructions) 7.4–7.8 MiB instead of 13.2;
  - smaller modules that run most of their code, 6–11% less: a 22,788-instruction Rust program
    7.2 instead of 7.7 MiB, binaryang's Zig benchmark 7.3–7.4 instead of 8.3;
  - the cost in time, best of eleven runs: compute-bound runs 2–6% slower (the Zig benchmark 265
    against 256 ms, `fib(30)` 190 against 187 ms, the CLI interpreting another module 1,082 against
    1,022 ms); the steady loop's best 371–377 against 387–396 Mops/s, its means even (348–352
    against 342–357). A first call pays its function's decode, about 18 ns an instruction.

### Fixed

- **The CLI built for WASI (`wasm32-wasip1`) can write files.** `wat -o` panicked writing a new
  file and refused to replace an existing one, under any runtime (wasmtime too). Three calls from
  Rust's standard library do not work on WASI preview 1: the process id (there is none), a file's
  read-only flag (WASI reports no permission bits, so every file looked read-only) and copying a
  file's permissions (unsupported). The temporary file's name now takes a random number from the
  host there, and the two permission steps are skipped; the host still refuses what it must. On a
  Unix host a guest can therefore replace a file that is read-only there, since it cannot see the
  flag.
- **The freestanding build (`no_std`, `wasm32-unknown-unknown`) compiles again.** The previous
  commit's boxed tables used `Box` without importing it, so only the `std` build compiled.
- **Validation was quadratic in imports × calls.** Validating each `call` scanned the imports and
  copied the callee's type, so 20,000 imports and 200,000 calls took 5.3 s to validate (wasm-tools:
  0.10 s). Both counts are the guest's to choose. Each function's type is now looked up once per
  module: 0.08 s.
- **A SIMD lane index past its shape is refused as invalid, not malformed.** This is the stage the
  spec gives (`simd_lane.wast` asserts it with `assert_invalid` 40 times). The decoder had refused
  it since T2. For `i8x16.shuffle` the check now comes after its operands are popped, as
  wasmparser's does. The interpreter now keeps a lane index within its shape, so an unvalidated
  module cannot index past a lane array.

## [3.0.0] — 2026-11-25 — wasmtime's refusals in its words, one-pass load, faster and leaner

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

Measured against 2.0.2 built today the same way: in the behaviour corpus and over wasmtk's corpus
(30,023 accepted pairs) no module changes verdict in either direction (the changes below are on modules
those corpora do not contain), the spec testsuite passes
64,603 / 0 / 0 over 288 files on both platforms above, and 2.0.2's integration tests pass against
this release. The CLI is 915,968 bytes (2.0.2: 845,824, +8.3%) and the C ABI DLL 583,680 bytes
(536,064, +8.9%): the growth is wasmtime's refusal sentences and limits, the one-pass load beside the
two-pass API it keeps, and the CLI's safe file writes. The cold start on the 48 KB benchmark module is
3.2–3.9 ms (2.0.2: 4.1–4.4) and the steady loop 192–223 Mops/s (166–181); a 105-byte module's cold
start is within noise (5–8 µs). These are three A/B rounds in one session; absolute figures move with
the machine between sessions (the efficiency figures below are another session's), so compare within a
pair.

**A breaking release** (the Rust API gains fields and error variants and loses three, modules past
wasmtime's implementation limits are refused, `wasmrt pin` and `wasmrt wat -o` write files differently,
and the minimum Rust version is 1.100; see Breaking Changes in the README). Refusals now name, almost
always, the byte wasmtime names, in its words.

### Added

- **Implementation limits**, wasmtime's values, each kept only where a measurement showed it
  needed. A module past one is refused at decode, at the offset wasmtime reports and in its words
  (`decode failed at offset 10: functions count exceeds limit of 1000000`). The limits: 1,000,000
  types, functions, imports, exports, globals and tags; 100,000 tables, element segments and data
  segments; 50,000 locals per function (params included); 1,000 params and 1,000 results per type;
  function bodies of 7,654,321 bytes; 10,000,000 elements per segment; 10,000 struct fields and
  `try_table` catches; and an effective type size below 1,000,000 for imports and exports together
  (a function or tag counts 2 plus its params and results, anything else 1). A count equal to its
  limit is accepted. Without them, a module of a few bytes or megabytes could claim gigabytes
  (100,000,000 locals in a 33-byte module claimed 1.5 GB). wasmtime's limits on name length,
  memory count, subtype depth, supertype count and type-index size are not enforced: measured, they
  protect nothing in wasmrt. The values are wasmparser's, credited in NOTICE and
  `third_party/LICENSES.md`.
- **Decoding and validation in one pass**, as wasmtime reads a module: `module::decode_validated`
  (or `module::parse`, then `Parsed::validate`, with the module's structure readable in between)
  reads the structure, validates every section outside the code, then decodes each function body
  one instruction at a time, checking each instruction as soon as it is read. It is meant to accept
  exactly what `decode` then `validate_with_features` accepts (both remain), and gave the same
  verdict and the same module on all 8,520 corpus and corrupted cases tested; where a module has
  more than one fault, it reports, as wasmtime does, an ill-typed instruction before a malformed one
  later in the same body. The CLI, the C ABI and the `.wast` runner use it. On 4,000 one-byte
  corruptions of the behaviour corpus, wasmrt's refusal names the offset wasm-tools 1.263 names
  (wasmparser, the parser wasmtime uses) in 3,165, against 3,056 before this change (with this
  release's decode work already in); loading takes the same time or a little less.
- **Validation refusals in wasmtime's words**: `type mismatch: expected i32 but nothing on stack`,
  `unknown table 3: table index out of bounds`, `unknown local 5: local index out of bounds`,
  `type mismatch: values remaining on stack at end of block`, `uninitialized local: 0`,
  `select operands have different types` and wasmparser's other sentences for the operand stack,
  unknown indices, immutable globals and fields, and alignment, with types named as wasmparser
  names them (`(ref null $type)`, `(ref func)`). They were wasmrt's own (`StackUnderflow`,
  `UndefinedTable`); a refusal wasmrt has no sentence for still names its kind.
  `validate::last_failure_message` returns them; the CLI and the C ABI print them. A memory access
  is judged on its alignment before its memory, `table.copy` on its source table before its
  destination, and a data-segment instruction without a data-count section after its proposal and
  its memory, as wasmparser judges them. Of the 3,165 corruptions above refused at wasmtime's
  offset, 3,156 are now refused in its words too (2,988 after the one-pass change, 2,964 before it).

### Fixed

- **C ABI: a host callback that called back into its own store was undefined behaviour.** Through
  a store pointer kept in its `env`, a callback could call `wasmrt_func_call` (or any function
  taking the store, `wasmrt_store_delete` included) on the store already running it; each made a
  second live mutable reference to that store (Miri: undefined behaviour). It is now refused — an
  error "the store is in use", or NULL, false or 0 — and the store cannot be deleted under the
  call. Calling into another store is unchanged. Miri runs the new test clean.
- **Two valid modules were refused, and one check was quadratic.** An `if` without `else` whose
  parameter is a subtype of its result (`(param (ref $t)) (result (ref null $t))`) was refused
  (the types had to be equal); `array.new_fixed` in unreachable code naming more operands than the
  body had instructions was refused. Both are accepted, as wasm-tools accepts them. And
  `array.new_fixed` in unreachable code no longer counts through every operand it names: a 400 KB
  body of them, quadratic in 2.0.2 too, took 116 s in an unreleased build of this one, and takes
  0.14 s.
- **The CLI never destroys a file it was given.** `wasmrt pin --db` treated a pin DB it could not
  read (a UTF-16 file, a permission error) as empty and overwrote it, and concurrent `pin` runs could
  drop each other's pins while all exited 0; `wasmrt wat x.wat -o x.wat` replaced its source with the
  binary. Now an unreadable DB is refused, `pin` holds the operating system's lock on `<db>.lock`
  across its read and write (released when the run ends, however it ends; the file stays beside the
  DB; on a filesystem without file locks, `pin --db` refuses), and both commands write a regular file
  whole or not at all (a temporary file renamed over it — except where, on Unix, the file's owner
  cannot be kept, below; keeping its permissions and, on Unix, its
  owner — a new file gets the usual mode; a symlink is written through, and a dangling one is
  refused; a read-only file is refused on every OS; a device such as `/dev/null` is written in
  place). The file is replaced, so another hard link to it keeps the old contents, and the file's
  directory must be writable. `pin --db` into a
  directory that does not exist is an error (it was created), and a line already in the DB is not
  appended again.
- **A file name could forge a pin.** `wasmrt pin <dir>` wrote each module's name into the pin DB as
  text, so on Unix a name containing a newline could add a line of its own — a digest the user never
  pinned, or a `# mode:` line. A name with a control character, or a Unicode line or paragraph
  separator (wazmrt reads the same DB), is now skipped with a warning. Also:
  `pin <dir>` no longer follows a symlinked directory (a link back into the tree recursed until the
  stack overflowed); with `--db`, the digest lines are printed only once recorded; a DB path that is
  not a regular file (`NUL`, a FIFO) is refused; a file whose owner cannot be kept (Unix) is written
  in place, once checked to be the same file.
- **A refusal points at the offending byte, in wasmtime's words.** With reference-types disabled,
  `call_indirect`'s table index must be the single byte `0x00`. wasmrt reported such a module at the
  instruction (`offset 598 … uses the disabled proposal`); it now reports the byte itself
  (`offset 604 … zero byte expected`), as wasmtime and wasm-tools do. The same holds for
  `memory.size` / `memory.grow` with multi-memory disabled.
- **Two invalid encodings were accepted with multi-memory disabled:** an overlong memory index on
  `memory.size` / `memory.grow` (`80 00`), and a memarg carrying the memory-index flag. Both are now
  refused, as wasm-tools refuses them.
- **A valid encoding was refused with reference-types disabled:** an overlong table index on
  `return_call_indirect`, which binaryang's shared definitions and wasm-tools both accept.
- **Every decode failure carries its byte offset** (`decode failed at offset 10: unexpected end of
  input`), on the CLI and in the C ABI's error strings — almost always the offset wasmtime reports. A vector
  whose count runs past its section, entry or body is read item by item, as wasmtime reads it: a
  malformed item is reported at itself, and otherwise the failure is where the bytes run out. A
  code section whose count differs from the function section's is refused at that count.
- **A malformed type is reported in wasmtime's words**, where wasmrt said `invalid composite type
  entry` for all of them: `invalid leading byte (0x99) for type`, `multiple supertypes`, `supertypes
  must be defined before subtypes` (at the rec group's start, once the group is read), `type index 0
  is not a function type`, and `unknown type 5: type index out of bounds` (an import's at the
  import's start).
- **Decode refusals are worded as wasmtime words them**, where wasmrt had one message for several
  of wasmtime's: `unexpected end-of-file`, `invalid value type` / `malformed reference type` /
  `invalid heap type` by context, `malformed section id`, `illegal opcode: 0x27`, `unknown 0xfc
  subopcode: 0x71`, the flag bytes of memories, tables, globals, tags and segments each in its own
  words, `invalid var_u32: integer representation too long`, and the others. Compared with
  wasm-tools on 4,000 one-byte corruptions of the behaviour corpus: the decode-stage refusals then
  agreed in words and offset except where wasmtime's validator reaches a function body's type error
  first — the difference the one-pass load (above) removes. Some still differ: 234 of the 4,000 in
  offset (mainly end-of-file positions, validation refusals outside a function body, which carry
  neither an offset nor wasmtime's words yet, and the memory-count limit wasmrt does not adopt), and 9
  in wording.
- **A function body's decode error waits for the rest of the module**, as in wasmtime: a structural
  fault later in the file (a section past the end, a count mismatch) is reported first. `else`,
  `catch` and `delegate` outside their block are refused while decoding, and a constant expression
  ends at its first `end`.
- **WASI on macOS:** removing a non-empty directory reported a generic I/O error, because the error
  codes were compared as raw numbers and macOS's differs from Linux's. They are now matched by kind.
- **`wasmrt wast`** chose a spec file's proposals from the path as typed, so running from inside
  the suite folder gave a proposal file every feature. It now uses the file's absolute path.

### Changed

- **Minimum Rust version 1.100** (was 1.85): the current stable release when 3.0.0 was cut; both
  targets build with it (`cargo +stable check`), and the tests run on the pinned nightly
  (`rust-toolchain.toml`). `pin` now holds the standard library's file lock on its DB.
- **C ABI (Rust side):** `wasmrt_store` is no longer `Freeze` — its contents sit in a `RefCell`
  (the store guard). An opaque type to C; nothing to change.
- **Faster calls, a faster start, and far less memory** (an efficiency review, 2026-11-24; measured on
  one Windows x64 machine, release build). A call reuses its frame's buffers instead of allocating
  eight times: `fib(32)` (7 million calls) 3.34–3.41 s → 1.09 s (a call-heavy loop; the steady
  loop gains less, as measured below). The cold start on the 48 KB benchmark
  module 3.1–3.3 ms → 2.35 ms; the steady loop 243–254 → 255–278 Mops/s. The CLI decodes a module once
  (it decoded the bare-path form twice; the second decode cost 1.16 ms), links WASI without copying
  the module, and does not free an instance it is about to exit from. An instance no
  longer holds two copies of every instruction, its per-instruction jump tables are a sixth of their
  size, and a decoded body keeps no spare capacity: a 7.3 MB function 1,861 → 828 MB, a million
  functions 990 → 329 MB, a million types 190 → 100 MB.
- `opcode::Instr` is 64 bytes, down from 80, with the new fields included.
- Release tooling: the crates.io read-back reads tar long-name and pax headers; the CLI tests keep
  their fixtures in cargo's build folder rather than the system temp folder. `rust-toolchain.toml`
  pins `nightly-2026-11-04`, the nightly CI builds with, instead of the moving `nightly`; on Windows
  the build host is `x86_64-pc-windows-gnu` (it was `x86_64-pc-windows-gnullvm`).

## [2.0.2] — 2026-11-19 — licence texts in every crate, and a five-class review before every release

Tested on: Windows 11 Pro 10.0.26300 (`win-x64`)
Tested on: Ubuntu 26.04.1 LTS under WSL (`linux-x64`)
Other platforms: not yet tested.

**The runtime behaves exactly as 2.0.1 does.** The public Rust API, `wasmrt.h` and the command line
are unchanged. The bump gate measured the floor since 2.0.1 as patch: 0 surface changes,
cargo-semver-checks patch on both libraries, 0 modules changing verdict in either direction, and
2.0.1's integration tests pass against this release (70 of 70). The spec testsuite passes
64,603 / 0 / 0 over 288 files on both platforms above.

**Size and speed.** Built the same way on the same compiler (nightly 2026-11-03, rustc `708c94ef0`),
2.0.2's CLI (845,824 B) and C ABI DLL (536,064 B) are byte-identical to 2.0.1's, so speed is
unchanged by construction. *(2.0.1's notes gave the DLL as 535,552 B; 2.0.1 rebuilt today gives
536,064 B, so the 512 B came from how that figure was taken, not from the code.)*

### Fixed

- **Every published crate now carries its licence texts.** Cargo packages only what is inside a
  crate's own folder, so `LICENSE-MIT`, `LICENSE-APACHE` and `NOTICE`, which sat at the repository
  root, were in no crate on crates.io. That left the MIT notice condition unmet, and Apache-2.0
  § 4(a) for the instruction-table data in `wasmrt-core` that is derived from wabt. All three crates
  now ship both licence texts, `NOTICE` and `third_party/` (the wabt licence and the ledger), and a
  release check keeps the copies identical to the root's. Versions up to 2.0.1 are affected and cannot
  be changed on crates.io; the licence they are under is the same.

### Added

- **A privacy statement** (README): wasmrt collects nothing and makes no network requests; it writes
  only the files you name and what a guest writes inside a directory you pass with `--dir`.

### Changed

- **Releases are tagged and published by CI** (no code change; the crates are unaffected). A push of
  `main` runs `.github/workflows/release.yml`, which only publishes: for a new version, CI's tag,
  the GitHub Release page from it, and the three crates published to crates.io through trusted
  publishing in dependency order, each read back. Every gate, the test suites included, runs
  locally before the push (`scripts/release.ts`); nothing is tagged or published by hand any more.
  `scripts/bump.ts` makes the `bump to vX.Y.Z` commit and runs the previous release's integration
  tests for a patch or a minor; `scripts/release.ts` checks and pushes `main` only. Every release is
  first reviewed in five classes (basic, hardening, licensing, security, privacy), and the release
  refuses to proceed until that review is recorded complete for the commit being released.

## [2.0.1] — 2026-11-09 — the release page through GitHub's REST API

**No code changes.** The three crates have the same source as 2.0.0, and the public Rust API,
`wasmrt.h` and the command line are unchanged; this release carries the release-workflow change and
the project records. The bump gate measured the floor since 2.0.0 as patch: 0 surface changes,
cargo-semver-checks patch on both libraries, and 0 modules changing verdict in either direction.

**Size and speed.** The source is identical, so any difference comes from the compiler. The repository
follows the current Rust nightly (`rust-toolchain.toml`), and that has moved since 2.0.0. Built the same
way in the same directory, the 2026-10-20 nightly gives exactly 2.0.0's sizes (CLI 846,848 B, C ABI DLL
534,528 B). The 2026-11-03 nightly gives a CLI of 845,824 B (1,024 B smaller) and a DLL of 535,552 B
(1,024 B larger). Speed, in six rounds that alternated between the two compilers on one machine: cold
start on the 48 KB module 3.58–4.09 ms with the new nightly against 3.36–3.70 ms with the old one, and
the steady loop about 2–4% slower at the median. Every range overlaps. Both compilers measured about
15% slower than on 2026-10-24, so the machine's state that day accounts for more than the compiler
does.

### Changed

- **The GitHub Release page is made through GitHub's REST API instead of the GitHub CLI.**
  `scripts/github-release.ts` makes the same page as before: the CHANGELOG heading as the title, and
  that section as the body. Before it writes anything, it checks that the CHANGELOG has a non-empty
  section for the version and that the tag exists on GitHub at the commit being released. It stops
  without writing if the page already exists, and after creating one it reads the page back and checks
  the tag again. Only the job that makes the page can write to the repository, and its checkout keeps no
  credential. `scripts/check-github-release.ts` tests the script against a mock API (17 checks), and
  the release workflow runs it before that job.

## [2.0.0] — 2026-10-24 — a validation correction, and binaryang D2 2.2.0

**One correction, and it is why this is a major release:** with reference-types disabled, wasmrt
now refuses an `exact` reference type it used to accept. The bump gate counts accepting fewer modules
as a breaking change even when the new answer is the correct one. **With every proposal enabled, the
default, nothing a module can observe has changed**, and no API changed: the public Rust API,
`wasmrt.h` and the command line are identical to 1.0.0.

**Size and speed, measured beside a 1.0.0 build on the same machine and toolchain:** the CLI is
846,848 B and the C ABI DLL 534,528 B, both the same size as 1.0.0. In process, cold start on a
48 KB module is 3.21–3.27 ms (1.0.0: 3.22–3.30) and the steady loop 235–246 Mops/s (1.0.0:
234–252), three interleaved rounds each: no change beyond noise.

### Fixed

- ⚠️ **Breaking (validation, `--features`): an `exact` reference type needs reference-types.**
  `(ref null (exact $t))` was judged by custom-descriptors alone, so it validated with
  reference-types off; it now needs reference-types, function-references or gc, and
  custom-descriptors, as binaryang D2 2.2.0's `typeRules` and wasm-tools 1.262 say. Found by
  binaryang's feature matrix (one module of 140, under one configuration of 49). With every
  proposal on, the default, nothing changes. ⚠️ The bump gate counts accepting less as MAJOR.
- **wasmrt is held to binaryang D2 2.2.0's type and encoding rules in `cargo test`** (re-pinned
  from 2.1.0): every value type under every combination of the features the rules name, and a
  module per encoding rule in both directions.

## [1.0.0] — 2026-10-24 — the conformance clear-out (T13)

**The official WebAssembly spec testsuite passes whole: 64,603 assertions over 288 files, none failed,
skipped or unrun.** At 0.9.0 it was 98.8% of the assertions run, over a smaller suite. Getting there
brought in every proposal the suite contains: custom descriptors (`exact` types), wide arithmetic,
custom page sizes, table64, custom annotations, and the legacy `delegate` form. This release also
ships tail calls, module pinning (`wasmrt pin`), a bound on runaway guests (`--max-iterations`),
wazmrt's command-line shape (so the two are interchangeable), and binaryang D2's `--features`.
⚠️ It is a **major** release: the README's Breaking Changes table lists every incompatible change
since 0.9.0, each with how to migrate.

### Size and speed (measured 2026-10-24, same machine and toolchain for both versions)

| artifact | 0.9.0 | 1.0.0 | change |
| --- | ---: | ---: | ---: |
| CLI, `wasmrt.exe` | 644,608 B | 846,848 B | **+31%** |
| C ABI, `wasmrt_capi.dll` | 1,235,456 B | 534,528 B | **−57%** |

- **The cdylib is less than half its 0.9.0 size.** Its crate type list included `rlib`, which kept
  link-time optimization from removing the engine's unused code. It is now a `cdylib` and
  `staticlib` only.
- ⚠️ **The CLI is 31% larger, and only part of that is attributed.** About 33 KiB is the static C
  runtime that makes it a single standalone file. The rest grew with the features added since 0.9.0
  (pinning and SHA-256, the WASI hardening, wazmrt's CLI shape, tail calls, the proposals above,
  the stricter text assembler), and has not been measured item by item. The optimization review (1.0.3)
  carries it.
- **Speed:** in process, cold start on a 48 KB module is 3.24–3.54 ms and the steady `sum(n)` loop
  197–226 Mops/s (three runs). 0.9.0 has no benchmark to run beside it. The loop is about 5% below
  the 2026-08 figure (~237 Mops/s, another session); that regression is still unattributed, and
  1.0.3 carries it too.

### Changed (2026-10-24)

- ⚠️ **Breaking (`--features`): binaryang D2's names and meanings** (the swappability contract's
  v37, which wazmrt also implements):
  - **presets** `wasm1`, `wasm2`, `wasm3`, `all`, plus `mvp` and `-all` (nothing on) and `lime1`;
  - a bare list now starts from NOTHING, `mutable-globals` included, and the new
    **`mutable-globals`** feature gates importing or exporting a mutable global;
  - **no feature set is refused** any more (`--features gc` used to fail);
  - **every reference type needs reference-types**, and the GC and exception types their own
    proposal as well (`anyref` needs reference-types AND gc; `exnref` reference-types AND
    exceptions); a concrete `(ref null? $t)` needs function-references or GC, while a non-null
    `(ref func)` / `(ref extern)` needs function-references (GC does not admit it). This is
    binaryang D2's `typeRules`, which are wasm-tools 1.262's rule, and matches `wasm-tools
    validate` on every value type under every combination of the four features;
  - an overlong `call_indirect` table index needs reference-types (WebAssembly 1.0 writes one zero
    byte);
  - `floats`, `bulk-memory-opt`, `legacy-exceptions`, `call-indirect-overlong`, `gc-types` and
    `mutable-global` (wasm-tools spellings) still work, with a deprecation warning;
    `annotations`, `code-metadata` and `compact-imports` are accepted and switch nothing.
- **C ABI:** `WASMRT_FEATURE_MUTABLE_GLOBALS` (18) is appended; no other value moves. An engine is
  created for any feature set (it used to refuse, for example, GC without function-references).

- **Two traps now say what the spec says.** `call_indirect` / `return_call_indirect` with an index
  past the end of the table traps as **"undefined element"** (it said "out of bounds table access"),
  and a float→int truncation of an out-of-range or infinite value traps as **"integer overflow"** (it
  said "invalid conversion to integer", which is now reserved for NaN). Whether a module traps is
  unchanged. ⚠️ Rust API: `Trap` gains the variant `UndefinedTableElement`.
- **`wasmrt wast` compares an `assert_trap`'s expected message** with the trap that happened; it used
  to accept any trap, which is how the two above went unseen.

- ⚠️ **Breaking (WASI): a guest sees ONLY the `--env` variables.** It no longer inherits the host's
  environment, which can carry secrets; with no `--env` the guest's environment is empty. Pass each
  variable it needs with `--env KEY=VALUE`. A repeated KEY replaces the earlier one, and an entry
  with an empty name (`--env =x`) is now an error (exit 1). This is the swappability contract's v35
  rule; wazmrt applies it. The C ABI is unchanged: it never inherited.

- **Versioning is SemVer 2.0.0, and the bump is a gate result.** `bun scripts/bump.ts` diffs the
  public surface (the Rust API, `wasmrt.h`, the CLI's flags and usage shapes) and which modules are
  accepted against the last release, and refuses a bump below what the diff requires. A version tag
  now runs the same check before the GitHub Release is created. Since 0.9.0 the diff requires a
  major version: the rows in the README's new Breaking Changes table.

### Changed (2026-10-23)

- ⚠️ **Breaking (CLI): a `--dir` / `--ro-dir` host path must say whether it is relative.** Write
  `./data`, `../data`, `.`, or an absolute path (`/p`; `C:/p`, `C:\p` or `\\srv\share` on Windows).
  A bare `data`, and a drive with no separator (`C:`, `C:Users`), are now an error with exit status 1,
  reported before anything touches the filesystem. This is the swappability contract's v27 rule;
  wazmrt already applies it.
- ⚠️ **Breaking (CLI): a host flag after the guest's first argument is an error.** In
  `wasmrt prog.wasm install --yes`, the `--yes` would never reach wasmrt, so it now fails (exit 1)
  instead of being passed to the guest. Write `prog.wasm install -- --yes` to give the guest its own.
  This covers the eleven exact host-flag names; `--yess`, `--dir=x`, `-la` and the like stay the
  guest's (contract v26/v28).
- **`--features=<list>` is accepted**, the same flag as `--features <list>`, with the same
  before-the-module-path rule.
- **`wasmrt wat` writes the same module bytes as `wasm-tools parse`**: consecutive locals of one
  type become one run, exports keep source order, and implicit types are numbered in source order.
  The modules mean exactly what they did; only the bytes changed, so a `.wat` file's **pin digest
  changes** with this release (and now matches wazmrt's). A `(@custom "name" …)` annotation is now
  the module's only `name` section.
- ⚠️ **Breaking (validation, measured against 0.9.0 by the behaviour carry-forward): two module shapes
  that 0.9.0 accepted with a proposal disabled are now refused**, as wasm-tools refuses them:
  - a table with an initializer, `(table 1 funcref (ref.null func))`, now needs function-references;
  - a `nullexternref` or `nullfuncref` value type now needs GC.

  With every proposal enabled (the default), nothing changes. Found by
  `bun scripts/carry-forward.ts v0.9.0 WORKTREE`; the floor this sets is recorded in
  `cmem/releasing.md`.
- **CLI messages:** a module refused for a disabled proposal now says "invalid module" once (it
  read `invalid module: invalid module: …`), and `wasmrt --help` indents the wrapped lines of a
  flag's description under that description instead of at column 0.
- **C ABI, Windows static library:** with current Rust toolchains, link with
  `-lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lsynchronization`; the last two are new. See
  `crates/wasmrt-capi/README.md`. The DLL is unaffected.

### Added

- **Tail calls — `return_call` and `return_call_indirect` (T9f).** The last unimplemented proposal in
  wasmrt's stated scope, so **1.0 is no longer blocked on a missing feature**. Decoder, validator,
  text assembler and interpreter, plus a `WASMRT_FEATURE_TAIL_CALL` config flag (**additive — the C
  ABI version stays 1**). Spec files reach `return_call.wast` 44/0/0, `return_call_indirect.wast`
  76/0/0 and `return_call_ref.wast` 46/0/0; the suite gains 125 passes and loses 125 skips.

  These are **real** tail calls: the interpreter no longer recurses on one. It reports the intended
  callee and unwinds, and the call loop reuses the same native frame at the same depth, so an
  unbounded chain runs in constant native stack — `countdown(5000000)` returns, where the identical
  function written with `call` exhausts the stack. Note the deliberate consequence: a replaced frame
  leaves no backtrace entry, because that is what replacing it means.

### Fixed

- **`return_call_ref` was not actually a tail call.** It called the callee and then jumped to the end
  of the body — every result correct, and the native stack grew on every hop, which is the one thing
  the proposal exists to prevent. Its conformance file read 40 passed / 7 failed, which reads as
  "nearly done" rather than "the feature is absent". Now implemented as real frame replacement, and
  pinned by a property test (1,000,000-deep self, mutual, table and typed-reference chains) because no
  `assert_return` can observe the difference.

- **`return_call_ref` rejected valid modules.** Its validator required the callee's results to *equal*
  the enclosing function's results; §3.3.8 says **subtype**. A function returning `(ref null $t)` may
  tail-call one returning `(ref $t)`. All three tail forms now share one check.

- **`return_call_indirect` assembled as `call_indirect`.** The shared emitter hard-coded the
  `call_indirect` opcode, so the text and the emitted module disagreed; it surfaced as a validator
  stack-height error three stages away.

- **Cross-module reference IDENTITY: a GC object's type index was read against the READER's
  module.** `gc_heap` is shared across a linking group, so objects cross module boundaries — and
  `type_index` is numbered by whichever module ALLOCATED the object. Reading it against the testing
  module was wrong in **both** directions: `ref.test` accepted a structurally different type and
  rejected the correct one. The accept side is the dangerous one — a `ref.cast` that wrongly succeeds
  lets the following `struct.get` read a field at another type's width and return a silently wrong
  value from a check that believed it had verified the type. `HeapObject` now carries its allocating
  instance (free — it lands in existing padding, pinned by a `size_of` assertion), and a concrete
  cross-instance match resolves both sides through the store-wide type registry.
  **Reported by the wazmrt project**, with a committed reproducer.

- **The same defect in the funcref path**, which the report did not cover and the spec testsuite does
  not reach: `ref_matches` fetched a funcref's type index from its owning module and then compared it
  against the testing module anyway — logged in its own comment as "approximate". Enumerating every
  type-identity comparison in the engine found two of four sites wrong.

- **Every CLI path that loads a module now accepts `.wat` text, not only `.wasm` binaries.**
  `wasmrt run prog.wat f`, `wasmrt wasi prog.wat` and `wasmrt prog.wat` assemble the text first and
  then decode, validate and run it exactly like a binary; previously all three failed with
  *"not a WebAssembly binary (bad magic)"* while the assembler sat in the same executable, reachable
  only as a separate `wasmrt wat` step. The reference oracle accepted `.wat` on its run path from the
  start, so this was a **port/oracle divergence** — the same shape as the validation gap above, just
  benign: a capability present in one runtime and absent in the other, with nothing comparing them.
  One helper serves all three loaders, so they cannot drift into accepting different things.
  Dispatch is on the file **extension**, which keeps the stage blamed for a failure honest: malformed
  text reports `cannot assemble`, malformed bytes `decode failed`. Validation still runs, on the
  assembled bytes — accepting text is not a way around it.

- **`wasmrt run` now validates before executing, and invalid-module reports match wasmtime.** For an
  ill-typed module wasmrt now prints `invalid module at offset 33 (function 0): type mismatch: expected
  i32, found i64` — the same byte offset (counted from the start of the module) and the same wording
  wasmtime 47 uses, plus the function index, which wasmtime does not print.
  `wasmrt_core::validate::last_failure_site()` exposes the offset and the two types to Rust embedders.
  Previously `wasmrt run` decoded and executed without type-checking at all, so an ill-typed module
  would run and print a plausible answer — while `wasmrt wasi`, one function away, refused the same
  bytes. §4.5.1 defines instantiation only for a valid module. `wasmrt_core` is `forbid(unsafe_code)`,
  so the exposure was a wrong answer rather than memory unsafety. Note `Instance::new` still takes an
  unvalidated `Module` **by design** (a wasmtime-style compile/instantiate split) — call
  `validate::validate` first; this is now documented as a precondition.

- **The start function now runs.** `(start $f)` was decoded, validated and reported by the CLI, but
  never executed — so a module whose initialization lived in its start function ran with every global
  at its declared default and no error reported anywhere. It now runs as the last step of
  instantiation (§4.5.5), after the data and element segments so it can observe them; a trap in it
  fails the instantiation.

- **`call_ref`, `return_call_ref`, `br_on_null` and `br_on_non_null` now assemble correctly.** The
  assembler did not know these four instructions take an immediate, so it emitted a bare opcode and
  left the operand in the token stream — producing either an undecodable module or a confusing
  `UnknownInstr` about the *following* token. They decoded and executed correctly all along; only the
  text assembler was affected.

### Changed

- **The text format is now strict about its source character set** (§6.2/§6.3). Control characters
  and `DEL` are rejected outside comments, source must be valid UTF-8, a raw control byte in a string
  must be written as an escape (`"\01"`, which is unchanged), and `$` must name something. Previously
  all of these were accepted — and a malformed identifier was silently **renamed** by a lossy UTF-8
  conversion, so two different ones could collide. Well-formed `.wat` is unaffected: the 534-file
  corpus assembles exactly as before.

- 🔒 **`--dir` no longer lets a guest CREATE symlinks.** A workload run has no need to plant links —
  composing modules over shared memory is the store's job — and denying it removes a guest-controlled
  primitive that another process could later repoint. Pass **`--allow-symlink`** for installer-shaped
  workloads that genuinely need it. **Following a pre-existing link is unaffected**; this governs
  creation only. `--ro-dir` denied it already. Library embedders are unchanged: `preopen_dir` takes an
  explicit rights mask, and the new `rights::READ_WRITE` is the CLI's default.

### Added

- **Validation failures name the function they occurred in** — `validation FAILED in function 8: …`
  rather than a bare verdict for a whole module. `wasmrt_core::validate::last_failure_func_index`
  exposes it to Rust embedders; `no_std` builds return `None`.

- **Trap backtraces.** A trap now reports the wasm call stack that produced it — function index, the
  byte offset of the trapping instruction (absolute from the start of the module, as `wasm-objdump`
  prints it), and the name from the name section when the guest carries one.
  - The CLI prints it to stderr beneath the trap line.
  - The C ABI's `wasmrt_trap_frame_count` / `wasmrt_trap_frame` were frozen in their final shape at
    0.9.0 and now return real frames: **no ABI change**, and existing callers keep working.
  - Rust embedders get `Store::backtrace()` / `Instance::backtrace()` and `frame_name()`.

## [0.9.0] — the `wasmrt.h` C ABI (stage T8)

wasmrt is now **embeddable from C**. This release adds the finalized `wasmrt.h` surface, the engine
configuration it needs, and a shared linker underneath both — plus two silent-wrong-output fixes that
the work surfaced.

### Added — the C ABI

- **`wasmrt.h`** — ~74 functions, wasmtime-*shaped* under our own names. Engine/config, store, module
  compile + introspection, a name-based linker with caller-based host callbacks, WASI preview 1,
  export calls, linear memory (raw view *and* bounds-checked copies), globals, traps and errors.
- **Checked value handles instead of a refcount object model.** `wasmrt_func_t` and friends are small
  copyable integers you never free. Each carries the identity of the store that issued it, so a handle
  from another store — or from a deleted one — is **rejected rather than followed** into someone else's
  resources. A zero-initialized handle (`wasmrt_func_t f = {0};`) is never valid.
- **Configurable proposals.** `wasmrt_config_set_feature` genuinely gates 14 WebAssembly proposals; a
  disabled one makes a module **invalid** at compile time, never part-way through execution. There is
  deliberately **no tail-call toggle** — base tail calls are not implemented, so a flag for them would
  gate nothing while reading as a control.
- **Configurable resource ceilings** — max memory bytes, table elements, call depth, GC objects, and
  exception boxes. Previously compile-time constants, and unreachable from an embedder.
- **`Linker` in `wasmrt-core`**, resolving imports by name in declaration order. The C ABI, the native
  Rust crate, WASI and the `.wast` runner now share one resolution authority.

### Fixed — two silent-wrong-output defects

Both produced a module that assembled, ran, and answered **wrongly** rather than being refused.

- **Table initializer expressions were dropped.** `(table 3 funcref (ref.func $f))` assembled to a table
  of nulls. The `0x40 0x00 tabletype expr` form is now parsed, encoded, decoded, validated and applied
  at instantiation; the binary form was previously rejected outright as an undefined value type.
- **Element-segment form 4 hardcodes `funcref`** and carries no type selector, so
  `(elem (i32.const 0) (ref func) …)` silently had its type rewritten. It now promotes to form 6.
- **Active element segments are checked by subtyping**, not by family with nullability normalized away —
  so a nullable `funcref` segment no longer satisfies a non-nullable `(ref func)` table.

### Conformance

Spec testsuite **61,033 passing / 738 failing / 3,075 skipped — 98.8%** across all 284 files (up from
61,013 / 751 / 3,094): `table.wast` 12 failures → 2, `elem.wast` 17 → 13.

### Gates

`tests/abi_symbols.c` (74/74 symbols resolve — link completeness), `tests/c_smoke.c` (compiled by a C
compiler against the shipped header, so it proves the header is valid C and matches the library), and
**Miri** over a randomized lifecycle fuzz. 351 workspace tests.

## [0.8.0] — WASI preview 1, host imports and module linking (stage T7)

wasmrt can now **run real compiled programs**. This release adds host imports, module-to-module
linking, and WASI preview 1 including the sandboxed filesystem — and makes the project's no-`unsafe`
rule mechanical rather than aspirational.

### Added — running real programs

- **Host imports** (`Instance::new_with_imports`). A module's declared imports link to host backings in
  declaration order. `HostFunc` is a **boxed closure**, not a function pointer plus a `void*` context —
  the context-pointer shape cannot be expressed without `unsafe`. `Caller` gives hosts **bounds-checked**
  `read`/`write`/`memory_len` over guest memory, so a wild guest pointer yields `None` rather than
  panicking the embedder.
- **Module linking on a shared store.** Resources are owned once by a `Store`; each instance holds an
  index map into it. A cross-instance call borrows two disjoint fields, so there is no `Rc`, no
  `RefCell`, no `unsafe`, and no borrow check on the interpreter's hot path. `Instance` is unchanged for
  single-module use.
- **WASI preview 1** (`wasmrt wasi <file.wasm> [args…]`): stdio, `args_*`, `environ_*`, clocks,
  `proc_exit`, and `random_get` backed by a **ChaCha20 CSPRNG seeded from the OS** — which fails loudly
  if the OS will not supply entropy rather than emitting predictable bytes.
- **A sandboxed filesystem**, reached only through explicit preopens: `--dir <host>[::<guest>]` and
  `--ro-dir` for read-only, which propagates to the whole subtree. **With no `--dir`, every path call
  returns `BADF`** — there is no implicit working directory. Roughly twenty `fd_*` / `path_*` calls,
  a rights lattice, and a resolver in which the escape properties hold *by construction*: `..` cannot
  rise above the preopen, an absolute symlink target re-bases to the preopen root, symlink targets are
  expanded through the same loop that vets the original path, and device/NT-namespace components are
  refused before the filesystem is touched. Calls that are not implemented report `NOSYS` rather than a
  silent success.

### Added — safety

- **`#![forbid(unsafe_code)]`** in `wasmrt-core` and the CLI; `#![deny(unsafe_code)]` in `wasmrt-capi`
  with a single documented exception for the `#[unsafe(no_mangle)]` a C export requires. Both crates
  already carried zero `unsafe`; the lints make the next one a compile error.

### Fixed

- **`call_indirect` read the wrong module's table** when several modules shared a store, because it
  indexed the store with a module-local index. `memory.init` had the mirror-image defect. Together these
  accounted for over 500 spec-suite failures.
- **A folded `br_table` emitted no label vector at all** — the assembler reported success for bytes no
  decoder could read.
- **`(data "a""b")` was accepted and silently concatenated** to `ab`. Tokens must now be separated by
  whitespace or a parenthesis.
- **Float literals that overflow are rejected** instead of quietly becoming infinity; only `inf` and
  `nan` may denote a non-finite value. The float grammar now follows the spec rather than Rust's parser
  (`.0` is malformed, `1.` is not), digit separators must sit between two **digits** (`0x_1` and `1_e1`
  were accepted), and a NaN payload is range-checked rather than masked into a different NaN.
- **`v128.const` is a constant expression.** The interpreter had evaluated it since 0.6.5 while the
  validator rejected it, so a module with a `v128` global was refused despite running correctly.
- **`table.copy` / `table.init` accept their index shorthands** (both indices may be omitted).
- **Quoted identifiers** (`$"a b"`) parse, and **annotations** (`(@id …)`) are skipped as the annotations
  proposal requires of a tool that does not implement them.

### Conformance

**98.8%** of the official WebAssembly spec testsuite — 61,013 passing, 751 failing, 3,094 skipped across
284 files, up from 98.4% (54,509 passing) at 0.7.0. **Every one of the 284 files now parses.** Skips are
never counted as passes: a construct this build cannot put to the test is reported separately.

## [0.7.0] — Text toolchain (stage T6) + the validator's deferred typing arms (completes stage T4)

Two stages in one release: wasmrt can now read and write the **WebAssembly text format**, run the
official **spec testsuite**, and type-check every construct it executes.

### Added — the text toolchain (stage T6)

- **`.wat` assembler** (`wasmrt::wat`, and `wasmrt wat <file.wat> [-o out.wasm]`). Assembles the text
  format to a binary: every module field, inline import/export clauses, the `(memory (data …))` and
  `(table … (elem …))` shorthands, sections 1–13, and both the flat and folded instruction forms.
  Multi-pass name resolution means names may point forward — a concrete `(ref $t)` can name a type
  declared later, and a module-level `(export …)` can name a function declared further down (the order
  binaryen emits).
- **Full opcode coverage**: the core language, bulk memory and table ops, **SIMD** (the whole `0xFD`
  fixed-width + relaxed set, including `v128.const`, shuffles and lane-carrying loads/stores),
  **atomics** (`0xFE`), **WasmGC** (`(type (struct …))` / `(array …)` / `(sub …)` definitions with
  packed `i8`/`i16` fields, struct fields resolvable **by name**, and the cast ops), and **exception
  handling** in both encodings.
- **Correctly-rounded float literals**, including hexadecimal (`0x1.abcp+3`) and the wasm
  `nan:canonical` / `nan:arithmetic` / `nan:0x…` spellings. Rust parses no hex floats at all, and a
  truncating parser emits a constant one ULP low — a *wrong value*, not a rejected one, so the same
  number written in decimal and in hex would compile to different modules.
- **`.wast` script runner** (`wasmrt::wast`, and `wasmrt wast <file|dir>…`): `assert_return`,
  `assert_trap`, `assert_exhaustion`, `assert_invalid`, `assert_malformed`, `assert_unlinkable`, plus
  the `invoke` / `get` / `register` actions, named modules, and the `binary` and `quote` module forms.
- **`wasmrt wast <dir>`** walks a testsuite and prints a pass profile with the worst files.

### Added — the validator's deferred typing arms (completes stage T4)

- **SIMD**, **atomics**, **WasmGC** and **exception-handling** typing. The validator now covers every
  construct the interpreter executes, so `wasmrt <file.wasm>` never reports `validation SKIPPED`.
  Atomics must be **exactly** naturally aligned (unlike a scalar or SIMD access, where a smaller
  alignment is a valid hint); struct and array references are checked at their **concrete** type rather
  than the family head, so `struct.get $b` cannot be applied to a `(ref $a)`.

### Conformance

First run against the official spec testsuite (284 files): **98.4% — 54,509 assertions passing**, 871
failing, 9,608 skipped. Skips are counted and reported **separately from passes** on purpose: a
construct this build cannot put to the test is not a pass, and most of them are modules needing host
imports, which arrive at T7. The remaining failures are tracked in the project's known-issues list.

### Notes

- **`delegate` is rejected by the assembler, the validator and the interpreter alike**, matching the
  frozen oracle. Assembling it would produce a module that type-checks yet silently mis-routes at run
  time.
- A **debug** build can overflow the native stack before the 512-frame recursion cap fires (release is
  correct). The cap deliberately matches the oracle rather than being tuned to one profile; see the
  project's known-issues list.

### Added
- **SIMD typing** (the `0xFD` family): a full signature table for the fixed-width and relaxed sets, plus
  the checks the deferred arm had skipped entirely — a memory-touching SIMD op now requires a memory to
  exist, its `memarg` memory index to be in range, its alignment to be within the op's natural maximum,
  and (memory64) its address operand to take the memory's own index type.
- **Atomics typing** (`0xFE`): notify/wait, atomic loads/stores, RMW, and cmpxchg. Atomics must be
  **exactly** naturally aligned — unlike a scalar or SIMD access, where a smaller alignment is a valid
  hint — so the validator enforces equality, not a maximum.
- **WasmGC typing**: `struct.new`/`new_default`/`get`/`get_s`/`get_u`/`set`, `array.new`/`new_default`/
  `new_fixed`/`get`/`get_s`/`get_u`/`set`/`len`, `ref.test`/`ref.cast`, and `br_on_cast`/`br_on_cast_fail`.
  Struct and array references are checked at their **concrete** type rather than the family head, so
  `struct.get $b` cannot be applied to a `(ref $a)` and reinterpret one field type as another. Packed
  `i8`/`i16` fields require the sign-aware `*_get_s`/`*_get_u`; immutable fields reject `*.set`.
- **Exception-handling typing**: `try_table` (each catch clause checked against its target label's types),
  `throw`, `throw_ref`, and the legacy `try`/`catch`/`catch_all`/`rethrow` frames. A legacy handler starts
  from the try's *entry* local-init state, since locals set in the body are not guaranteed on the path
  that arrived via a thrown exception — the same rule `else` follows.

With this, **stage T4 (validate) is complete**: the validator covers every construct the interpreter
executes. `wasmrt <file>` no longer reports `validation SKIPPED` for SIMD, atomic, GC, or EH modules.

### Notes
- **`delegate` is rejected by the validator too**, matching the frozen oracle — so the text and binary
  paths agree, and a module that validates is one the interpreter can actually run.
- Full `assert_invalid` / `assert_malformed` conformance against the official spec testsuite is the **T6**
  gate; this release's gate is the ported oracle typing rules plus per-arm vectors.

## [0.6.9] — Interpreter: exception handling (stage T5, slice 10)

### Added
- **Exception handling in both encodings.** The modern **exnref** encoding — `try_table` with all four
  clause kinds (`catch`, `catch_ref`, `catch_all`, `catch_all_ref`), `throw`, and `throw_ref` — and the
  **legacy** encoding — `try`/`catch`/`catch_all`/`rethrow`. Tags are resolved from the tag section, a
  thrown exception carries its tag's parameters as its payload, and `catch_ref`/`catch_all_ref`
  materialize an `exnref` that `throw_ref` can re-raise later.
- **Exceptions unwind across call frames**: an exception thrown in a callee is offered to each caller's
  handlers as it unwinds, and reaching the top of an invocation with no match surfaces as an
  uncaught-exception trap. A real trap (or an exception no handler matches) keeps unwinding untouched.
- Two new traps: **uncaught exception** and **too many live exception references** (the `exnref` box
  budget — there is no collector, matching the GC heap's treatment).

### Notes
- **`delegate` is rejected, matching the frozen wazmrt oracle.** `delegate l` re-raises "at label `l`",
  routing that can skip handlers an ordinary outward unwind would run; the oracle does not implement it
  and its validator refuses it outright. wasmrt matches: reaching a delegating `try` while unwinding
  traps loudly rather than silently mis-routing. Every other legacy construct is fully supported.
- The two encodings unwind differently, and the difference is load-bearing: a `try_table` clause branches
  **out of** the try_table to its target label, while a legacy `catch` runs **inside** the try, whose
  label stays live so `rethrow` can still name it. A `throw` from inside a legacy handler propagates
  outward rather than re-matching the handler it is already in.
- EH **typing** remains part of the deferred 0.5.x validator work — the validator reports EH bodies as
  unchecked rather than guessing, and `wasmrt <file>` prints `validation SKIPPED` for them. Execution is
  unaffected.

## [0.6.8] — Interpreter: memory64 (stage T5, slice 9)

### Added
- **memory64** — a module declaring a 64-bit-indexed linear memory (the limits `i64` flag) now runs end
  to end and is conformance-tested. Addresses, counts, and page counts carry the memory's own index type:
  loads/stores, `memory.size`/`grow`/`fill`/`copy`/`init`, active data-segment offsets, the `0xFE` atomic
  family, and the `v128` load/store family all take an `i64` address on a 64-bit memory. A `memarg`'s
  static offset may exceed `u32` on such a memory (a 32-bit memory still rejects that at validation), and
  a 64-bit memory may declare up to 2^48 pages.
- **Mixed-width `memory.copy`** — with one 64-bit and one 32-bit memory, each address keeps its own index
  type and the count is the narrower of the two (`i32`), per the proposal.

The 64-bit plumbing itself shipped with linear memory in **0.6.2** (the `is64` limits flag, `u64`
`memarg` offsets, per-memory address typing in the validator, and the interpreter's index-type-aware
address pop); this release proves it with 18 conformance vectors and lifts the use-case matrix cell.

### Notes
- **Tables stay 32-bit-indexed.** The memory64 proposal's 64-bit *table* extension is out of scope: the
  frozen wazmrt oracle rejects an `i64` table type as malformed, and wasmrt matches that byte for byte.
- A 64-bit memory may *declare* far more than this instance will back. The per-instance memory budget
  (1 GiB) still applies, so a huge declared minimum fails instantiation with a memory-limit error rather
  than attempting the allocation.

## [0.6.7] — Interpreter: threads / atomics (stage T5, slice 8)

### Added
- Execution for the **threads proposal's atomic operations** (the `0xFE` family): atomic loads/stores
  (`i32`/`i64` and the 8/16/32-bit widths), the read-modify-write ops (`add`/`sub`/`and`/`or`/`xor`/
  `xchg`) and `cmpxchg`, `memory.atomic.wait32`/`wait64`/`notify`, and `atomic.fence`. A `shared` memory
  (limits flag) is now tracked through instantiation.
- Two new traps: **unaligned atomic access** (an atomic's effective address must be naturally aligned to
  its width — stricter than ordinary loads/stores) and **`wait*` on a non-shared memory**.

### Notes
- **Single-threaded semantics** (matching the frozen wazmrt oracle): every atomic access is trivially
  atomic and `atomic.fence` is a no-op. `wait*` never blocks — a value mismatch returns `1` ("not
  equal"), a match returns `2` ("timed out", since no other thread can `notify`); `notify` always wakes
  `0`. This is a conforming implementation for a single-threaded engine; genuine multi-threaded execution
  is out of scope for the interpreter.

## [0.6.6] — Interpreter: multi-memory (stage T5, slice 7)

### Added
- **Multi-memory** — running a module with more than one linear memory is now conformance-tested and
  supported end to end: a load/store's `memarg` selects its memory (the alignment-flag `0x40` + memory
  index), `memory.copy` can move bytes **between two different memories**, `memory.size`/`grow`/`fill`/
  `init` act on their memory index, and an active data segment can target any memory (the flag-`0x02`
  explicit-`memidx` form). Instantiation creates every declared memory and applies each active data
  segment to its own memory.

The memory-index infrastructure itself shipped with linear memory in **0.6.2** (indices were threaded
through decode, validate, and every memory op from the start); this release adds the multi-memory
conformance vectors — distinct-memory routing, an active data segment initializing memory 1, and a
cross-memory `memory.copy` — and lifts the use-case matrix cell.

## [0.6.5] — Interpreter: SIMD (stage T5, slice 6)

### Added
- Execution for the **entire fixed-width SIMD proposal plus relaxed SIMD** (the `0xFD` `v128` family,
  ~230 sub-opcodes): `v128.const`, all lane shapes' splat / extract_lane / replace_lane, `i8x16.shuffle`
  / `swizzle`, lane-wise integer & float arithmetic, comparisons (lane masks), shifts, saturating
  add/sub, min/max, `avgr_u`, `abs`/`neg`/`popcnt`, bitwise ops + `bitselect`, `any_true`/`all_true`/
  `bitmask`, narrow/extend/`extmul`/`extadd_pairwise`/`dot`/`q15mulr_sat`, int↔float conversions
  (convert / `trunc_sat` / demote / promote), all v128 loads/stores (incl. `load_splat`, `load_extend`,
  `loadN_zero`, `loadN_lane` / `storeN_lane`), and the relaxed ops (each pinned to one deterministic
  choice — e.g. `relaxed_trunc` → saturating, `relaxed_madd` → double-rounding).
- `v128.const` is now valid in **constant expressions**, so a module may declare a `v128` global.
- **WasmGC `v128` fields** now execute (a struct/array field of type `v128`) — the 0.6.4 deferral is lifted.

So `wasmrt run` executes SIMD modules — e.g. `i32x4.extract_lane(i32x4.add(splat a, splat b))`.

### Changed
- **The interpreter value slot is now 128-bit** (`Value = u128`). A `v128` occupies a single stack /
  local / table / global / GC-field slot, so the whole engine stays on the "one slot per value" model —
  `select`, `drop`, branch arity, locals, and call marshaling never reason about slot width. This is an
  idiomatic-Rust divergence from wazmrt (which stores a `v128` as two `u64` slots and carries width
  tables); observable behavior is identical. Scalars and references live in the low 64 bits, so the
  `NULL_REF` / `I31_TAG` sentinel invariants are unchanged.

## [0.6.4] — Interpreter: WasmGC (stage T5, slice 5)

### Added
- Execution for the WasmGC reference-types proposal: unboxed `i31` (`ref.i31`, `i31.get_s`/`get_u`),
  `ref.eq`, heap **structs** (`struct.new`/`struct.new_default`/`struct.get`/`get_s`/`get_u`/`struct.set`),
  heap **arrays** (`array.new`/`new_default`/`new_fixed`/`get`/`get_s`/`get_u`/`set`/`array.len`), and the
  casts `ref.test`/`ref.cast` + `br_on_cast`/`br_on_cast_fail`.
- A managed GC heap on the `Store` (`Vec<HeapObject>`), with packed `i8`/`i16` struct/array field storage
  (sign/zero-extended on `struct.get_s`/`get_u`), a per-run object budget, and the runtime subtype check
  behind the casts.

So `wasmrt run` now executes GC modules — allocate a struct/array, mutate a field, read it back, and
test/cast references at runtime.

### Notes
- The load-bearing sentinel order holds: `null_ref` (`u64::MAX`) is checked **before** `i31_tag`
  (`1<<63`), so a null reference never masquerades as an `i31`.
- Deferred to later slices (reject loudly, never silent-accept): `v128` GC fields (land with SIMD), and
  GC allocation inside constant expressions (e.g. `struct.new` in a global initializer).

## [0.6.3] — Interpreter: tables + reference types (stage T5, slice 4)

### Added
- Execution for tables and reference types: `call_indirect` (table lookup + runtime signature check),
  `table.get`/`set`/`size`/`grow`/`fill`/`init`/`copy`, `elem.drop`, and the reference ops `ref.null`,
  `ref.is_null`, `ref.func`, `ref.as_non_null`, `br_on_null`/`br_on_non_null`, `call_ref`/`return_call_ref`.
- Element-segment initialization at instantiation (active segments applied to their table; passive kept
  for `table.init`; declarative dropped), and `ref.null`/`ref.func` in constant expressions.
- A per-instance table-entry budget bounds a hostile `table` declaration or `table.grow`.

So `wasmrt run` now executes indirect calls — e.g. a `dispatch(op, a, b)` that calls `table[op](a, b)`.

### Notes
- The load-bearing slot-encoding sentinel is in place: `null_ref` = `u64::MAX` (a funcref is a small
  function index, so they never collide); GC's `i31_tag` will be checked after it.

## [0.6.2] — Interpreter: linear memory (stage T5, slice 3)

### Added
- Execution for linear memory: all loads/stores (i32/i64/f32/f64, the 8/16/32-bit widths with sign/zero
  extension), `memory.size`/`memory.grow`, the bulk ops (`memory.copy`/`fill`/`init`, `data.drop`), and
  **active data-segment initialization at instantiation**. Effective addresses are computed and
  bounds-checked overflow-safely, with per-memory (memory64) address typing.
- A per-instance memory budget (1 GiB default) bounds a hostile declaration/grow. Memory is
  `alloc_zeroed`-backed, so a large declared minimum costs address space, not resident memory (matching
  the oracle's demand-zero behavior without a raw page allocator).

So `wasmrt run` now executes functions that use linear memory — a value stored into memory and loaded
back round-trips correctly.

### Changed
- The interpreter's mutable runtime state (globals, memories, dropped-data flags) is now bundled in a
  `Store` threaded as `&mut`, so a recursive `call` reborrows it cleanly.

## [0.6.1] — Interpreter: float arithmetic (stage T5, slice 2)

### Added
- Execution for f32/f64: arithmetic (`add`/`sub`/`mul`/`div`), NaN-propagating `min`/`max` (with correct
  signed-zero results), `abs`/`neg`/`copysign`, comparison, and rounding (`ceil`/`floor`/`trunc`/`nearest`
  with ties-to-even); float↔int conversions — trapping (`trunc_f*`) and saturating (`trunc_sat_f*`),
  `convert_*`, `demote`/`promote`, and `reinterpret`. So `wasmrt run` now handles floating-point compute
  (`wasmrt run fadd.wasm add 1.5 2.25` → `3.75`).
- Rounding is implemented with bit manipulation, so it works in the freestanding `no_std` build too.

### Notes
- `sqrt` uses the platform math library and so is available with the default `std` feature; a
  freestanding `no_std` build traps on `sqrt` until a software implementation lands. Everything else float
  is `no_std`-clean.

## [0.6.0] — Interpreter: integer compute (stage T5, first slice)

wasmrt can now **run** a WebAssembly function — `wasmrt run <file.wasm> <fn> [args...]`.

### Added
- `wasmrt-core::interp` — a switch-dispatched interpreter over the IR (untyped `u64` value slots;
  validation has proven the types). `Instance::new` instantiates an import-free module (decodes each
  body, precomputes control-flow targets, evaluates global initializers); `invoke` runs an exported
  function.
- Execution for the **integer-compute** language: i32/i64 arithmetic, comparison, bitwise, shifts/rotates,
  sign-extension and wrap/extend conversions; structured control flow (`block`/`loop`/`if`/`else`/`br`/
  `br_if`/`br_table`/`return`); direct `call` including **recursion** (depth-capped); `local.*`,
  `global.*`, `drop`, `select`, and constants. Integer div/rem trap on zero and `INT_MIN / -1`.
- **`wasmrt run`** — parses arguments to the export's parameter types and prints the typed results
  (e.g. `wasmrt run fac.wasm fac 10` → `3628800`).

### Scope
- This first slice is **integer compute**. Float arithmetic, linear memory, tables, reference types,
  GC, SIMD, threads, and exception handling execute in later 0.6.x slices; until then those ops **trap
  loudly** (`UnsupportedInstruction`), never silent-wrong. Modules with imports aren't runnable yet
  (`ImportsUnsupported`).

## [0.5.0] — Validator, core language (stage T4)

wasmrt now **type-checks** a module against the WebAssembly spec (§3) — `wasmrt <file.wasm>` reports
`validation OK` / `FAILED`.

### Added
- `wasmrt-core::validate` — the spec validation algorithm (an abstract operand-value stack + a
  control-frame stack with a bottom `unknown` for unreachable code), plus module-level checks:
  function/code count match, const-expr typing (globals, element/data offsets), element & data segment
  rules, memory/table limits (§3.2.5), tag types, pairwise-distinct export names, the start signature,
  and the `C.refs` undeclared-function-reference rule (§3.4.10).
- Per-op typing for the **core language**: control flow, `call`/`call_indirect`/`call_ref`, parametric
  (`drop`/`select`), variable + local-initialization tracking, references (`ref.null`/`func`/`is_null`/
  `as_non_null`/`br_on_null`/`br_on_non_null`/`eq`/`i31`), tables, bulk memory, and all loads/stores/
  numeric ops — with load/store alignment and per-memory (memory64) address typing.
- Resource caps (max control depth, max locals) that refuse amplification a tiny module could drive.
- `wasmrt <file.wasm>` now prints a validation verdict alongside the summary.

### Scope
- Validation typing for **SIMD, threads/atomics, GC struct/array objects + casts, and exception
  handling is deferred to v0.5.x** (it gets real coverage against the spec testsuite at T6). Those ops
  **reject loudly** (`UnsupportedValidation` → the CLI prints "validation SKIPPED") rather than
  silently accept — so an "OK" verdict is always trustworthy.

## [0.4.0] — Module decode (stage T3)

wasmrt can now decode a whole WebAssembly module — the first release you can point at a `.wasm`.

### Added
- `wasmrt-core::module` — a full binary decoder: header + every core section (type, import,
  function, tag, table, memory, global, export, element, code, data, data-count, start) and the custom
  `name` section. Every import and export is resolved to its full `Extern` type.
- Two-pass type-section decode (a kind pre-scan) so a `(ref $t)` can forward-reference a later type in
  the same rec group; GC struct/array composite types with packed fields and declared subtyping.
- memory64 support in limits (the 64-bit index flag → u64 page counts); multi-value, reference, and
  typed-ref value types; all 8 element-segment variants and the 3 data-segment forms.
- Malformed-binary rejection ported from the oracle: bad magic/version, undefined value types, reserved
  mutability/limits flags, non-UTF-8 names (§5.2.4), self-referential supertypes, data-count mismatch.
- **`wasmrt <file.wasm>`** now decodes a module and prints a summary (sections, types, functions,
  imports/exports, memories/tables/globals, data/element segments, start) — plus `-h`/`--help`.
- Owned data model (`Vec`/`String`), so a decoded `Module` outlives its input bytes and frees on drop.

### Changed
- 15 decode/rejection test vectors ported from wazmrt 1:1.

## [0.3.0] — Opcode IR + body decoder (stage T2)

The shared instruction authority, ported from the wazmrt oracle.

### Added
- `wasmrt-core::opcode` — the complete `Op` table (every core, reference, GC, SIMD, atomic,
  bulk-memory, table, and exception-handling opcode), the `Instr` IR with pre-parsed immediates, and
  `decode_body`, which turns a function body's raw bytes into a `Vec<Instr>`.
- All four prefix families decode: `0xFC` (saturating truncation, bulk memory, table ops), `0xFD` (the
  full v128 SIMD set), `0xFB` (WasmGC), and `0xFE` (threads/atomics). Immediates that own data
  (`br_table`, typed `select`, `try_table`) hold a `Vec` and free themselves — no manual cleanup.
- The internal-tag-vs-wire-byte invariant is enforced: a raw byte in `0xD7`–`0xFA` (a tag whose real
  encoding is a prefix + sub-opcode) is rejected, and lane/heap/block-type immediates are range-checked
  at decode.
- Decode test vectors ported from wazmrt 1:1 (local/add, block+const+load, br_table, s33-range
  rejection, typed-select validation, SIMD `v128.const`, unknown-opcode and raw-internal-tag rejection).

### Note
- Consistent with the oracle, the saturating-truncation bytes `0xC5`–`0xCC` are also accepted as raw
  single-byte forms (their canonical encoding is `0xFC 0x00`–`0x07`).

## [0.2.0] — Types + reader (stage T1)

The decode primitives, ported from the wazmrt oracle and verified 1:1 against its test vectors.

### Added
- `wasmrt-core::types` — WebAssembly value types as a `ValType` `u32` newtype with concrete typed
  references bit-packed in the high bits (bit 31 concrete, bit 30 nullable, bits 28–29 family, bits 0–27
  index); `RefHeap` with the WasmGC subtyping relation; `SectionId`, `ExternKind`, and the `DecodeError`
  set.
- `wasmrt-core::reader` — a zero-copy `Reader` cursor: bounds-checked reads and spec-correct LEB128
  (`u32`/`u64`/`i32`/`i64`/`s33`) that reject over-long encodings and out-of-range values (§5.2.2), plus
  fixed little-endian and float-bit reads.
- Test vectors ported from wazmrt (LEB accept/reject edges) plus ValType bit-packing and subtyping tests.
  All modules stay `no_std` and compile libc-free to `wasm32`.

## [0.1.0] — Scaffold (stage T0)

First release: the crate exists and the build is real on every target surface. No runtime yet.

### Added
- Three-crate Cargo workspace: `wasmrt-core` (no_std-friendly runtime library), `wasmrt-capi`
  (`staticlib` + `cdylib` C ABI, ships `wasmrt.h`), and `wasmrt` (the CLI binary).
- `wasmrt-core` module tree stubbed to mirror the wazmrt source layout, populated bottom-up in later
  releases.
- C ABI version handshake (`wasmrt_abi_version`) proving the `extern "C"` boundary links as both a
  static and a shared library.
- Size-first release profile; builds verified on native (CLI + static lib + cdylib) and freestanding
  `wasm32-unknown-unknown` (no_std, libc-free).

[Unreleased]: https://github.com/synapticforge1/wasmrt/compare/v0.8.0...HEAD
[0.8.0]: https://github.com/synapticforge1/wasmrt/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/synapticforge1/wasmrt/compare/v0.6.9...v0.7.0
[0.6.9]: https://github.com/synapticforge1/wasmrt/compare/v0.6.8...v0.6.9
[0.6.8]: https://github.com/synapticforge1/wasmrt/compare/v0.6.7...v0.6.8
[0.6.7]: https://github.com/synapticforge1/wasmrt/compare/v0.6.6...v0.6.7
[0.6.6]: https://github.com/synapticforge1/wasmrt/compare/v0.6.5...v0.6.6
[0.6.5]: https://github.com/synapticforge1/wasmrt/compare/v0.6.4...v0.6.5
[0.6.4]: https://github.com/synapticforge1/wasmrt/compare/v0.6.3...v0.6.4
[0.6.3]: https://github.com/synapticforge1/wasmrt/compare/v0.6.2...v0.6.3
[0.6.2]: https://github.com/synapticforge1/wasmrt/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/synapticforge1/wasmrt/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/synapticforge1/wasmrt/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/synapticforge1/wasmrt/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/synapticforge1/wasmrt/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/synapticforge1/wasmrt/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/synapticforge1/wasmrt/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/synapticforge1/wasmrt/releases/tag/v0.1.0
