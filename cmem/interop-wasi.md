<!-- Part of the wasmrt ⇄ wazmrt swappability contract (interop.md is its entry point and holds the CONTRACT VERSION).
     Added at v54 (2026-12-17, W18). -->
# interop — §3.8 What each WASI call answers (v54)

🔒 **v54 (2026-12-17, W18; owner: "complete WASI preview 0 and preview 1").** Before v54 the contract fixed WASI only
through the CLI (preopens, the sandbox, §3) and left each call's answer to each runtime. From v54 the calls below
answer as listed on both, so one guest sees the same errno from either. The oracle is **wasmtime 51.0.0**, measured
by wasmrt on win-x64 on 2026-12-17 with hand-written guests; where wasmrt chose otherwise it says so (⚖️) and why.
Errno names are preview 1's. Every call checks every pointer it will write BEFORE any effect (C71, C2 below).

## §3.8a Preview 1: the calls W18 added (before v54 wasmrt answered each `NOSYS`)

- `fd_filestat_set_times(fd, atim, mtim, fstflags)` and `path_filestat_set_times(fd, lookup, path, atim, mtim,
  fstflags)`: set what the flags ask (`ATIM` / `MTIM` an exact time, `ATIM_NOW` / `MTIM_NOW` now); a field with
  neither stays. A time and "now" for one field, or an unknown flag bit, is `INVAL` (wasmtime: `INVAL`). A stream is
  `BADF`. Rights: `FD_FILESTAT_SET_TIMES` / `PATH_FILESTAT_SET_TIMES`, else `NOTCAPABLE`. Not following a final
  symlink sets the LINK's times; ⚖️ where the host language has no call for that (wasmrt on unix: Rust's std has no
  `lutimes`) it is `NOTSUP`, never the target's times.
- `fd_fdstat_set_rights(fd, base, inheriting)`: ⚖️ **rights only NARROW** (preview 1's definition): asking for one the
  fd lacks is `NOTCAPABLE`, and the narrowed fd is held to them (a write after dropping `FD_WRITE` is `NOTCAPABLE`).
  A stream is `NOTSUP`; no fd is `BADF`. wasmtime 51 answers `NOTSUP` for every fd: it no longer keeps rights.
- `fd_allocate`: `NOTSUP` (wasmtime: `NOTSUP`): no preallocation is made.
- `proc_raise(sig)`: `NOTSUP` for a signal 0-30 (wasmtime: `NOTSUP`); ⚖️ a number past 30 is `INVAL` (wasmtime
  TRAPS: an invalid enum value; a trap for a bad argument is wasmtime's binding layer, not WASI).
- `clock_time_get` / `clock_res_get`: realtime (0) and monotonic (1); monotonic never goes back. The CPU-time clocks
  (2, 3) are `BADF` (wasmtime: `BADF`); an id past 3 is ⚖️ `INVAL` (wasmtime traps). A resolution is each host's.
- `poll_oneoff(in, out, n, nevents)`: `n` = 0 is `INVAL` (wasmtime: `INVAL`). Every subscription, every event slot
  and `nevents` are checked first: `FAULT` before any wait. A subscription on an fd that is not open, or asking to
  read a stream that only writes (or the reverse), fails the WHOLE call `BADF` (wasmtime: the same), not one event.
  A clock (relative, or absolute with flag 1) is due when its time has come; a CPU-time clock waits as a monotonic
  one (wasmtime: the same). Everything due at the call is reported together, in subscription order; with nothing
  due the call waits for the soonest clock. A regular file is ready at once (read: `nbytes` = bytes past its
  position); stdout / stderr are ready to write at once. ⚖️ A runtime that cannot ask whether stdin has input
  (wasmrt: Rust's std cannot) reports it ready and lets the read wait; wasmtime may report it not yet ready.
- Sockets, on listeners the HOST opened (`--tcplisten`, §2.2): `sock_accept(fd, flags, out)` (`flags` only
  `NONBLOCK`, else `INVAL`), `sock_recv` (`RECV_PEEK`, `RECV_WAITALL`; other bits `INVAL`), `sock_send` (no flag:
  `INVAL` otherwise), `sock_shutdown(fd, how)` (`how` 1-3, else `INVAL`); `fd_read` / `fd_write` / `fd_fdstat_get`
  (filetype 6, `socket_stream`) / `fd_fdstat_set_flags` (`NONBLOCK`) / `fd_close` / `poll_oneoff` on them. On an fd
  that is no socket: `NOTSOCK`; no fd: `BADF` (wasmtime: both). A connection call on a listener: `NOTCONN`. A
  non-blocking call that would wait: `AGAIN`. A short transfer reports what moved; an error only when nothing did.
  ⚖️ No oracle: wasmtime 51 dropped its legacy `-S tcplisten` ("components do not support"); POSIX's answers.
  A guest cannot open, bind, connect or resolve anything: preview 1 has no call for it.

## §3.8b Preview 0 (`wasi_unstable`)

A guest importing from `wasi_unstable` gets preview 1's calls with preview 0's three layouts, and nothing else differs
(wasmtime 51 `-S preview0`, the same guest: byte-identical output):

- `fd_seek`'s `whence`: 0 is `CUR`, 1 `END`, 2 `SET` (preview 1: `SET`, `CUR`, `END`); 3 and up `INVAL`.
- `filestat` (`fd_filestat_get`, `path_filestat_get`): 56 bytes; `nlink` is a u32 at 20; size, atim, mtim and ctim at
  24, 32, 40, 48. Nothing is written past the 56th byte.
- A clock subscription is 56 bytes: `identifier` (u64) at 16, the clock id at 24, timeout 32, precision 40, flags 48.

wasmtime 51 refuses `wasi_unstable` unless `-S preview0` is given; both runtimes accept it by default (they did
before v54, answering it with preview 1's layouts, which was wrong for the three above).

## Status

- wasmrt: built 2026-12-17 (W18), tests in `wasi/mod.rs` (`set_times_…`, `rights_only_narrow_…`,
  `raise_allocate_and_the_clocks_…`, `poll_reports_…`, `preview_0_has_…`, `a_guest_accepts_on_a_host_listener_…`);
  unreleased (the next MINOR).
- wazmrt: to build. Its `src/wasi.zig` decides each call itself; check each row with the same guests.
