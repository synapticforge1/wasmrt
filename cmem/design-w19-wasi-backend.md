# W19 step 3 — WASI behind a backend the JavaScript side supplies: the scope

Status (2026-12-18): **intent agreed** (owner, 12-18: "I agree with the design intent and the savings noted"):
shape B below, beginning with a virtual directory; nothing built. Decisions D1-D4 are the owner's. Facts are from
the tree at `7b71f36`.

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

## 6. Decisions for the owner

- **D1, where the files live:** (a) in the runner, the tree Rust's, JS filling and reading it through exports
  (recommended: no JS call per operation, nothing asynchronous, the same rules); or (b) JS callbacks per operation
  (the tree in JS; every read crosses the boundary; asynchronous storage would need JSPI at once).
- **D2, one tree for every guest in a runner** (recommended; a library and its user see the same files) or one each.
- **D3, the public API is additive** (a parallel table; `FdEntry` unchanged), so 5.2.0 stays a MINOR (recommended).
- **D4, order:** phase 1 before W20, or W20 first.
