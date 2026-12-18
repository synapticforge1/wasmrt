<!-- Part of the wasmrt ⇄ wazmrt swappability contract (interop.md is its entry point and holds the CONTRACT VERSION).
     The newest change-log entries; interop-changelog-1.md (v53 to v30) was full. -->
# interop — §6 Change log, v54 onward

## 6. Change log (continued in interop-changelog-1.md)

- **54**
  - date: 2026-12-17
  - change: 🔒 **§3.8 (new part, `interop-wasi.md`): what each WASI call answers; §2.2 `--tcplisten <addr>`; §2.4a a
    fourteenth exact name** (W18; owner: "complete WASI preview 0 and preview 1", "proceed with items 1 through 5
    before we do the next release"). Preview 1 complete: `poll_oneoff`, the two set-times calls,
    `fd_fdstat_set_rights` (narrowing only), `proc_raise` and `fd_allocate` (`NOTSUP`), the clocks by id, and sockets
    on host-opened listeners (`sock_accept` / `recv` / `send` / `shutdown`). Preview 0 (`wasi_unstable`) gets its
    own `fd_seek` whence, 56-byte `filestat` and 56-byte clock subscription. Each answer measured against wasmtime
    51.0.0 (win-x64, 2026-12-17); four chosen otherwise, each marked ⚖️ with its reason: rights narrow (wasmtime:
    `NOTSUP`), a bad signal or clock id is `INVAL` (wasmtime traps), a link's times are `NOTSUP` where the host
    cannot set them, stdin is ready to poll where the host cannot ask. Sockets have no oracle (wasmtime 51 dropped
    `tcplisten`). Written and built by wasmrt (the pen), unreleased; wazmrt to mirror and build.
