# W19 step 3 — WASI behind a backend the JavaScript side supplies: the scope

Status (2026-12-18): **intent agreed** (owner, 12-18: "I agree with the design intent and the savings noted"):
shape B below, beginning with a virtual directory. **D1-D4 decided** (owner, 12-18: "D1: in the runner, D2: yes,
D3: Additive, D4: Build Phase 1 before W20"): the tree is Rust's, one per runner, additive API, phase 1 before W20.
**Phase 1 BUILT 12-18, committed `c6bb05f`** (surface `a26525e`, 49 new, 0 gone), §7. Facts in §1-6 are from the tree at `7b71f36`.

## 1. What it is for

In `wasmrt-web` a guest's WASI goes guest → `wasmrt-core`'s WASI → Rust `std` → the runner's own WASI imports →
the JS shim. The runner gives a guest args only: **no preopened directory, so a guest in a browser reads and writes
no files.** The gain is that: a directory the page supplies (dropped files, `fetch`, the browser's storage), files
the guest writes offered back. Second: size, at most 102,766 B of 600,896 (WASI's share of the runner, measured);
third: one layer less per WASI call (I/O-heavy guests only; not measured). Linking (`wr_define`) is unchanged.

## 2. The shape agreed: B, the rules stay in the core

All of WASI's rules stay in `wasmrt-core` (contract v54: pointers checked before any I/O, rights, the sandbox walk,
preview 0's layouts, the fd table), so a guest behaves the same in the CLI, the C ABI and a browser, and the
existing tests keep covering it. Only the storage under a preopen changes. Not shape A (the JS shim answering WASI
itself): a second WASI, outside the suite and the contract, that would drift.

## 3. What is there today (the seams)

- `wasi/fs.rs` (2,342 lines): the fd table and every path / file call, on host paths (`DirFd.host: PathBuf`) and
  `std::fs::File` (`FileFd.file`). `DirFd`, `FileFd`, `FdEntry` and their fields are **public**: changing them is a
  MAJOR. W18 met the same constraint for sockets with a table parallel to `slots` (`FdTable::socks`), no new variant.
- `walk` is the sandbox; it reads the host (`symlink_metadata`, `read_link`) one component at a time.
- `mod.rs` dispatches; `poll.rs` and `sock.rs` sit beside. Clocks and random are already the core's own.

## 4. The proposed build, in phases (each measured and reviewed)

1. **A virtual directory** in the core: an in-memory tree (directories, regular files; no symlinks, no hard links,
   times kept) and its fd entries in a parallel table, as sockets. `WasiCtx::preopen_virtual(name, &tree)`; every
   path and file call answers on it with the same checks, errnos and layouts as on a host directory. The runner
   gives each WASI guest the shared tree as `/` and exports `wr_fs_put / wr_fs_get / wr_fs_list / wr_fs_remove`;
   `wasmrt-web.mjs` wraps them; the page (`index.html`) gets a drop zone and download links.
2. **Size:** a `wasmrt-core` feature for the host filesystem (default on), off in `wasmrt-web`, so `std::fs` code
   leaves the runner. Measured against the 102,766 B ceiling.
3. **Streams:** stdout / stderr to the page as written (a JS callback per write), stdin from the page.
4. **Later, if wanted:** blocking calls (stdin, `poll_oneoff` waits) through a Worker or JSPI; persistence (the
   page syncs the tree with the browser's storage). Sockets do not exist in a browser.

## 5. Checking

The WASI unit tests that use a temporary directory run again on a virtual one; a differential run gives the same
guest the same files as a host directory (CLI) and as a virtual one (runner) and requires the same output and
files; `web-check.ts` and the page in headless Edge; the contract's WASI rows hold for both.

## 6. Decisions (all four the owner's, 12-18: (a), one tree, additive, phase 1 first)

- **D1, where the files live:** (a) in the runner, the tree Rust's, JS filling and reading it through exports
  (recommended: no JS call per operation, nothing asynchronous, the same rules); or (b) JS callbacks per operation
  (the tree in JS; every read crosses the boundary; asynchronous storage would need JSPI at once).
- **D2, one tree for every guest in a runner** (recommended; a library and its user see the same files) or one each.
- **D3, the public API is additive** (a parallel table; `FdEntry` unchanged), so 5.2.0 stays a MINOR (recommended).
- **D4, order:** phase 1 before W20, or W20 first.

## 7. Phase 1 as built (12-18; measured; `c6bb05f`)

- **Core, `wasi/vfs.rs`:** `VirtualDir` (`Arc<Mutex<Tree>>`, so `WasiCtx` keeps Send / Sync / unwind-safe: the
  surface check shows 49 new items, 0 gone); an arena of nodes, a directory a `BTreeMap` of names; its fds in
  `FdTable::virt`, parallel as `socks`; `vfs::routes` sends a call there when its fd is virtual (a prefix check
  first, so clocks and random pay two compares). The walk is `fs::walk_beneath`'s algorithm; set-times share one
  rule (`fs::wanted_times`). No symlinks (NOTSUP / INVAL); hard links to files; XDEV across trees or to a host
  directory; a limit (default 256 MiB: contents, names, 128 B a node), NOSPC with a partial write first; a node is
  freed, and its number reused, only when no name and no fd holds it; iterative walks (20,000 deep in a test).
- **Proof:** `a_guest_sees_the_same_answers_from_a_virtual_and_a_host_directory`, 122 calls and checks each with
  its expected answer, on a scratch host directory and on a tree (a deliberately wrong expectation fails it, by
  label); 9 more vfs tests. web-check: `tests/wasi-fs/fs_guest.rs` (rustc, wasm32-wasip1, `std::fs` through
  wasi-libc: relative and absolute paths, listing, mkdir -p, append, rename, rmdir, the refusals) prints the same
  and leaves the same files in the runner (Bun), in headless Edge (the page, `file=` / `show=`) and on the CLI with
  a host directory as `/`. Workspace tests 722, clippy std / no_std / web clean.
- **Runner:** one tree per runner (`State::fs`), every WASI guest's `/` read-write; it outlives `wr_reset`.
  Exports `wr_fs_put / get / mkdir / remove / list`; `runner.fs.*` in `wasmrt-web.mjs`; the page's drop zone,
  list and download links.
- **Size: 645,881 B, from 600,896 (+44,985, +7.5%).** Unstripped: vfs functions 33.5 KB, `BTreeMap` 9.3 KB; a
  sort of the listing (5 KB) was dropped for a pre-order walk. A sorted `Vec` would save the B-tree's 9 KB at
  O(n) per insert (a guest could make that quadratic): kept. Phase 2 (the host filesystem out of the runner) is
  the size lever.
- **Speed: no change beyond noise.** HEAD's and this runner, alternated, best of 7 (Bun 1.4.5, Deno 2.9.9):
  `sum(1e7)` 91-101 / 92-107 ms (Bun), 145-155 / 148-156 (Deno, one 312 outlier); 1e6 `clock_time_get` 135-139 /
  130-151; `random_get` 67-86 / 72-80; stdout `fd_write` alone, 6 rounds: 283-318 / 273-294.
