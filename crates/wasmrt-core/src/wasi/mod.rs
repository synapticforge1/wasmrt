//! `wasi` — WASI **preview 1** host imports. **Requires `std`** (real OS clocks and I/O).
//!
//! Ported at **T7** (`cmem/archive/roadmap-to-2.0.2.md`). This layer covers the non-filesystem surface:
//! stdio, `args_*`, `environ_*`, clocks, `random_get`, `proc_exit`, plus the calls a libc
//! start-up probes (`fd_prestat_*`, `fd_fdstat_get`). The sandboxed filesystem lands next,
//! on the **zero-dep handle-stack resolver** (owner decision, 2026-08-04). **Invariant when
//! it does:** secure BY CONSTRUCTION — never resolve a full guest path string; resolve one
//! component at a time through held handles; `..` never rises above the preopen; absolute
//! symlink targets re-base to the preopen root. See `cmem/security-model.md`.
//!
//! **`random_get` is a ChaCha20 CSPRNG seeded once from the OS** ([`crate::rng`], owner
//! decision 2026-08-04, matching the frozen oracle). If OS entropy is unavailable,
//! [`WasiCtx::new`] fails rather than emitting predictable bytes.
//!
//! # Shape
//!
//! A [`WasiCtx`] holds the process-ish state (args, environ, the RNG, the streams, the exit
//! code). [`link`] walks a module's declared imports **by name** and returns the positional
//! [`Imports`] the interpreter wants, so a module may declare them in any order and may
//! import only the subset it uses.
//!
//! Unimplemented calls return **`NOSYS`** rather than trapping. That is what a real WASI
//! host does and what guests are written to handle — and unlike a silent wrong answer, the
//! guest sees it.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::interp::{i32_value, Caller, Imports, Trap, Value};
use crate::module::Module;
use crate::rng::ChaCha20Rng;

// --- errno (WASI preview 1) ---------------------------------------------------

/// Preview-1 `errno` values. These are the ABI's own numbering, not the host's.
pub mod errno {
    pub const SUCCESS: i32 = 0;
    pub const ACCES: i32 = 2;
    /// A non-blocking socket call that would have to wait (W18).
    pub const AGAIN: i32 = 6;
    pub const BADF: i32 = 8;
    pub const EXIST: i32 = 20;
    pub const FAULT: i32 = 21;
    pub const INVAL: i32 = 28;
    pub const IO: i32 = 29;
    pub const ISDIR: i32 = 31;
    pub const LOOP: i32 = 32;
    /// A guest path longer than any host accepts (`fs::PATH_MAX`, 128 KiB).
    pub(crate) const NAMETOOLONG: i32 = 37;
    pub const NOENT: i32 = 44;
    /// A virtual directory past its limit (W19 step 3).
    pub(crate) const NOSPC: i32 = 51;
    pub const NOSYS: i32 = 52;
    /// A socket call that needs a connection, on a listener (W18).
    pub const NOTCONN: i32 = 53;
    pub const NOTDIR: i32 = 54;
    /// A socket call on an fd that is not a socket (W18), as wasmtime answers it.
    pub const NOTSOCK: i32 = 57;
    /// A call this host does not support for that fd or argument (W18): `fd_allocate`, `proc_raise`, as
    /// wasmtime answers them.
    pub const NOTSUP: i32 = 58;
    pub const NOTEMPTY: i32 = 55;
    /// The sandbox said no: the path would leave the preopen, or the fd lacks the right.
    pub const NOTCAPABLE: i32 = 76;
    pub const PERM: i32 = 63;
    /// A write to a pipe whose reader is gone, or (from the CLI's writer) to a closed stream.
    pub const PIPE: i32 = 64;
    pub const SPIPE: i32 = 70;
    /// A rename or link between a virtual directory and anything else (W19 step 3).
    pub(crate) const XDEV: i32 = 75;
}

pub const ERRNO_SUCCESS: i32 = errno::SUCCESS;
pub const ERRNO_BADF: i32 = errno::BADF;
pub const ERRNO_FAULT: i32 = errno::FAULT;
pub const ERRNO_INVAL: i32 = errno::INVAL;
pub const ERRNO_NOSYS: i32 = errno::NOSYS;
pub const ERRNO_NOTCAPABLE: i32 = errno::NOTCAPABLE;

pub mod fs;
mod poll;
mod sock;
pub mod vfs;

/// Preview-1 file descriptors for the standard streams.
const FD_STDIN: i32 = 0;
const FD_STDOUT: i32 = 1;
const FD_STDERR: i32 = 2;

/// Where a standard output stream goes.
enum Sink {
    /// Straight to the host's stdout/stderr.
    Inherit,
    /// Buffered, so tests (and embedders) can read what the guest wrote.
    Capture(Vec<u8>),
    /// The embedder's own writer ([`WasiCtx::with_stdout_writer`]). The `wasmrt` CLI passes one that
    /// knows when the process's stream is CLOSED — Rust's std reports a write to a closed stdout as a
    /// success on every platform — and records the first failure, so the run can exit 1 (contract v47, §2.3).
    Writer(OutputWriter),
}

/// The writer an embedder gives [`WasiCtx::with_stdout_writer`] / [`WasiCtx::with_stderr_writer`]. The bounds keep
/// [`WasiCtx`] `Send`, `Sync` and unwind-safe, as it was before the writers existed: without them, holding a writer
/// took all four away from every `WasiCtx`, a breaking change (found by `scripts/surface.ts`, 2026-12-17).
pub type OutputWriter = Box<dyn std::io::Write + Send + Sync + std::panic::UnwindSafe + std::panic::RefUnwindSafe>;

impl Sink {
    /// ⚠️ The result is RETURNED, not discarded. This swallowed the error and `fd_write` still
    /// reported the full length as written, so a closed pipe (`wasmrt … | head -1`) or a full disk
    /// looked like success to the guest — which is how a program ends up believing it flushed.
    fn write(&mut self, fd: i32, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Sink::Capture(buf) => {
                buf.extend_from_slice(bytes);
                Ok(())
            }
            Sink::Inherit => {
                use std::io::Write;
                if fd == FD_STDERR {
                    std::io::stderr().write_all(bytes)
                } else {
                    std::io::stdout().write_all(bytes)
                }
            }
            Sink::Writer(w) => w.write_all(bytes),
        }
    }
}

/// The process-like state a WASI guest sees.
pub struct WasiCtx {
    args: Vec<Vec<u8>>,
    /// `KEY=VALUE` pairs, already in the flat form the ABI hands back.
    env: Vec<Vec<u8>>,
    stdin: Vec<u8>,
    stdin_pos: usize,
    /// Read the PROCESS's stdin at each `fd_read(0, …)` instead of `stdin` (letter C56, 4.1.0;
    /// [`WasiCtx::inherit_stdin`]). Off by default: a library embedder decides what a guest reads.
    stdin_inherit: bool,
    stdout: Sink,
    stderr: Sink,
    rng: ChaCha20Rng,
    /// Set by `proc_exit`; the CLI reports it as the process status.
    exit: Option<i32>,
    /// The guest's file descriptors. Slots 0/1/2 are stdio; preopens are added by
    /// [`WasiCtx::preopen_dir`] and are the **only** way a guest reaches the filesystem.
    fds: fs::FdTable,
}

impl WasiCtx {
    /// Build a context with OS-seeded randomness and inherited stdout/stderr.
    ///
    /// Returns `None` if the OS will not supply entropy — **failing loudly rather than
    /// seeding predictably** is the point of the decision in `cmem/design-decisions.md`.
    #[must_use]
    pub fn new() -> Option<WasiCtx> {
        Some(WasiCtx {
            args: Vec::new(),
            env: Vec::new(),
            stdin: Vec::new(),
            stdin_pos: 0,
            stdin_inherit: false,
            stdout: Sink::Inherit,
            stderr: Sink::Inherit,
            rng: ChaCha20Rng::from_os()?,
            exit: None,
            fds: fs::FdTable::new(),
        })
    }

    /// A context with a **fixed** RNG seed and captured output — for tests and reproducible
    /// runs. Never use the fixed seed where unpredictability matters.
    #[must_use]
    pub fn deterministic(seed: [u8; 32]) -> WasiCtx {
        WasiCtx {
            args: Vec::new(),
            env: Vec::new(),
            stdin: Vec::new(),
            stdin_pos: 0,
            stdin_inherit: false,
            stdout: Sink::Capture(Vec::new()),
            stderr: Sink::Capture(Vec::new()),
            rng: ChaCha20Rng::from_seed(seed, [0u8; 12]),
            exit: None,
            fds: fs::FdTable::new(),
        }
    }

    /// Set the guest's `argv`. By convention `args[0]` is the program name.
    #[must_use]
    pub fn with_args<I: IntoIterator<Item = S>, S: AsRef<[u8]>>(mut self, args: I) -> WasiCtx {
        self.args = args.into_iter().map(|a| a.as_ref().to_vec()).collect();
        self
    }

    /// Set the guest's environment from `KEY`/`VALUE` pairs.
    #[must_use]
    pub fn with_env<I, K, V>(mut self, vars: I) -> WasiCtx
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<[u8]>,
        V: AsRef<[u8]>,
    {
        self.env = vars
            .into_iter()
            .map(|(k, v)| {
                let mut e = k.as_ref().to_vec();
                e.push(b'=');
                e.extend_from_slice(v.as_ref());
                e
            })
            .collect();
        self
    }

    /// Provide bytes the guest can read from stdin.
    #[must_use]
    pub fn with_stdin(mut self, bytes: impl AsRef<[u8]>) -> WasiCtx {
        self.stdin = bytes.as_ref().to_vec();
        self.stdin_inherit = false;
        self
    }

    /// Give the guest the PROCESS's stdin, read on demand: each `fd_read(0, …)` does one read of the
    /// host's stdin straight into the guest's first non-empty buffer, so an interactive guest gets a
    /// line as it is typed, and a pipe's bytes as they arrive (EOF when the host's stdin ends). 🆕
    /// 4.1.0 (letter C56, rsxtk: a guest's `std::io::stdin().read_line(..)` read nothing). Replaces
    /// any [`WasiCtx::with_stdin`] bytes; the last of the two called wins. The CLI's `wasi` mode turns
    /// it on, as wasmtime and wazmrt give a command its stdin.
    #[must_use]
    pub fn inherit_stdin(mut self) -> WasiCtx {
        self.stdin = Vec::new();
        self.stdin_pos = 0;
        self.stdin_inherit = true;
        self
    }

    /// Buffer stdout/stderr instead of inheriting the host's.
    #[must_use]
    pub fn capture_output(mut self) -> WasiCtx {
        self.stdout = Sink::Capture(Vec::new());
        self.stderr = Sink::Capture(Vec::new());
        self
    }

    /// Send what the guest writes to fd 1 to `w`, instead of the process's stdout. 🆕 (contract v47,
    /// §2.3): an embedder that must notice output that could not be written — a closed stream, a pipe
    /// whose reader is gone, a full disk — gets every write, and its error goes back to the guest as the
    /// errno. Replaces [`WasiCtx::capture_output`] for this stream; the last call wins.
    #[must_use]
    pub fn with_stdout_writer(mut self, w: OutputWriter) -> WasiCtx {
        self.stdout = Sink::Writer(w);
        self
    }

    /// [`WasiCtx::with_stdout_writer`] for fd 2.
    #[must_use]
    pub fn with_stderr_writer(mut self, w: OutputWriter) -> WasiCtx {
        self.stderr = Sink::Writer(w);
        self
    }

    /// What the guest wrote to stdout, if captured.
    #[must_use]
    pub fn stdout(&self) -> Option<&[u8]> {
        match &self.stdout {
            Sink::Capture(b) => Some(b),
            Sink::Inherit | Sink::Writer(_) => None,
        }
    }

    /// What the guest wrote to stderr, if captured.
    #[must_use]
    pub fn stderr(&self) -> Option<&[u8]> {
        match &self.stderr {
            Sink::Capture(b) => Some(b),
            Sink::Inherit | Sink::Writer(_) => None,
        }
    }

    /// The code passed to `proc_exit`, if the guest called it.
    #[must_use]
    pub fn exit_code(&self) -> Option<i32> {
        self.exit
    }

    /// Grant the guest access to `host_path`, which it will see as `guest_name`.
    ///
    /// **This is the only way a guest reaches the filesystem.** With no preopen, every
    /// `path_*` call returns `BADF` and the sandbox is total. `rights` is the ceiling for
    /// the whole subtree — pass [`fs::rights::READ_ONLY`] and nothing opened beneath it can
    /// write, because `path_open` intersects each new fd with the directory's inheriting
    /// rights.
    ///
    /// The host path is canonicalized once, here, so every later walk starts from a root
    /// that is already free of symlinks and `..`.
    ///
    /// # Errors
    /// The preview-1 errno if `host_path` is not a readable directory.
    pub fn preopen_dir(
        &mut self,
        host_path: &std::path::Path,
        guest_name: &str,
        rights: u64,
    ) -> Result<i32, i32> {
        let host = fs::canonical_root(host_path)?;
        Ok(self.fds.insert(fs::FdEntry::Dir(fs::DirFd {
            host,
            preopen_name: Some(String::from(guest_name)),
            rights_base: rights,
            rights_inheriting: rights,
        })))
    }

    /// Builder form of [`WasiCtx::preopen_dir`], for the common read-write case.
    ///
    /// # Errors
    /// The preview-1 errno if the directory cannot be preopened.
    pub fn with_preopen(
        mut self,
        host_path: &std::path::Path,
        guest_name: &str,
        rights: u64,
    ) -> Result<WasiCtx, i32> {
        self.preopen_dir(host_path, guest_name, rights)?;
        Ok(self)
    }

    /// Give the guest the virtual directory `dir` (an in-memory tree, [`vfs::VirtualDir`]), which it will see as
    /// `guest_name`, with `rights` as the ceiling for the whole tree, as [`WasiCtx::preopen_dir`] gives a host
    /// directory. Returns the fd. 🆕 W19 step 3: every guest given a clone of the same `dir` sees the same files,
    /// and the embedder keeps a handle to put files in and take them out. Preopen directories before listeners.
    pub fn preopen_virtual(&mut self, dir: &vfs::VirtualDir, guest_name: &str, rights: u64) -> i32 {
        self.fds.insert_virt(vfs::VFd::preopen(dir, guest_name, rights))
    }

    /// Builder form of [`WasiCtx::preopen_virtual`].
    #[must_use]
    pub fn with_virtual_preopen(mut self, dir: &vfs::VirtualDir, guest_name: &str, rights: u64) -> WasiCtx {
        self.preopen_virtual(dir, guest_name, rights);
        self
    }

    /// Hand the guest a TCP listener the host opened, as the next free fd, and return that fd. 🆕 W18.
    ///
    /// **This is the only way a guest reaches the network**: preview 1 has no call that opens, binds or connects
    /// a socket, so the guest can accept connections on this listener and talk on them, and nothing else. Add
    /// listeners AFTER the preopened directories: a libc finds its preopens by asking fd 3, 4, … until one is
    /// not a directory, so a listener before them would hide them. The listener keeps its blocking mode until
    /// the guest sets `NONBLOCK` on it.
    pub fn preopen_listener(&mut self, listener: std::net::TcpListener) -> i32 {
        self.fds.insert_sock(sock::Sock::Listener { l: listener, ready: None, nonblock: false })
    }

    /// Close every fd the guest holds, files, directories and sockets, leaving only the three standard streams. 🆕
    /// W18: an embedder that ends the process without dropping the context (the CLI does, to skip freeing the
    /// instance) calls this first, so a connection the guest left open closes cleanly: on Windows a socket the
    /// process exit closes is RESET, and the peer may lose the guest's last reply.
    pub fn close_fds(&mut self) {
        self.fds = fs::FdTable::new();
    }

    /// Builder form of [`WasiCtx::preopen_listener`].
    #[must_use]
    pub fn with_listener(mut self, listener: std::net::TcpListener) -> WasiCtx {
        self.preopen_listener(listener);
        self
    }
}

/// A shared handle to the context: every host closure holds one, and the borrow is taken
/// only inside a host call — never on the interpreter's hot path.
pub type SharedCtx = Rc<RefCell<WasiCtx>>;

/// Wrap a context for linking.
#[must_use]
pub fn shared(ctx: WasiCtx) -> SharedCtx {
    Rc::new(RefCell::new(ctx))
}

// --- guest memory helpers -----------------------------------------------------
//
// WASI guests export memory 0. Every accessor is bounds-checked and turns a bad pointer
// into `FAULT`, so a guest passing garbage gets an errno rather than aborting the host.

const MEM: u32 = 0;

fn read_u32(c: &Caller<'_>, addr: u32) -> Option<u32> {
    let b = c.read(MEM, u64::from(addr), 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn write_u32(c: &mut Caller<'_>, addr: u32, v: u32) -> Option<()> {
    c.write(MEM, u64::from(addr), 4)?
        .copy_from_slice(&v.to_le_bytes());
    Some(())
}

fn write_u64(c: &mut Caller<'_>, addr: u32, v: u64) -> Option<()> {
    c.write(MEM, u64::from(addr), 8)?
        .copy_from_slice(&v.to_le_bytes());
    Some(())
}

/// Whether a result slot of `size` bytes at `ptr` (a count, an fd, an offset the call writes back) is in guest
/// memory. Checked with the buffers, BEFORE any I/O or other effect (letter C71, C2): a wild one was found only
/// after the bytes had gone out, so the guest was told FAULT (nothing written) when everything was, and a retry
/// wrote it twice.
fn slot_ok(c: &Caller<'_>, ptr: u32, size: usize) -> bool {
    c.read(MEM, u64::from(ptr), size).is_some()
}

/// Read an `iovec` array: `count` pairs of (pointer, length).
///
/// ⚠️ **`count` is the guest's number, so it sizes nothing until it has been checked.** This was
/// `Vec::with_capacity(count as usize)`, and `fd_write(1, 0, 0xFFFF_FFFF, 8)` asked for ~34 GiB and
/// aborted the host before a single bounds check ran — a one-line denial of service from inside the
/// sandbox, under `panic = "abort"`. The array itself must fit in guest memory, which is the real
/// bound and needs no arbitrary ceiling: 8 bytes per entry, and the whole range readable.
fn read_iovecs(c: &Caller<'_>, ptr: u32, count: u32) -> Option<Vec<(u32, u32)>> {
    let bytes = u64::from(count).checked_mul(8)?;
    // Reading the whole array first also answers FAULT before anything is allocated.
    c.read(MEM, u64::from(ptr), usize::try_from(bytes).ok()?)?;
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let base = ptr.checked_add(i.checked_mul(8)?)?;
        out.push((read_u32(c, base)?, read_u32(c, base.checked_add(4)?)?));
    }
    Some(out)
}

/// Whether `fd` is one of the three standard streams, which the context owns directly
/// rather than the fd table.
fn is_stdio(fd: i32) -> bool {
    fd == FD_STDIN || fd == FD_STDOUT || fd == FD_STDERR
}

fn arg(args: &[Value], i: usize) -> i32 {
    args.get(i).map_or(0, |&v| crate::interp::as_i32(v))
}

/// Write an errno into the result slot. Every WASI call returns one.
fn errno(results: &mut [Value], code: i32) -> Result<(), Trap> {
    if let Some(r) = results.first_mut() {
        *r = i32_value(code);
    }
    Ok(())
}

// --- the call implementations -------------------------------------------------

fn fd_write(
    ctx: &SharedCtx,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let (iovs, n, nwritten) = (
        arg(args, 1) as u32,
        arg(args, 2) as u32,
        arg(args, 3) as u32,
    );
    if fd != FD_STDOUT && fd != FD_STDERR {
        return errno(results, ERRNO_BADF);
    }
    let Some(vecs) = read_iovecs(c, iovs, n) else {
        return errno(results, ERRNO_FAULT);
    };
    // Every iovec, and the count's slot (C71, C2), is checked first, so a wild one is FAULT with nothing written,
    // as on a file.
    if !slot_ok(c, nwritten, 4) || vecs.iter().any(|&(ptr, len)| c.read(MEM, u64::from(ptr), len as usize).is_none()) {
        return errno(results, ERRNO_FAULT);
    }
    // Small iovecs go out together through one buffer of at most `fs::BOUNCE` bytes, a large one directly (review
    // of 5.1.2, H-F1's sibling: stderr is unbuffered, so each iovec was a host write, and each was copied into a
    // new `Vec` first). A failed write is reported, not counted: what went out before it still did, so the count
    // returned with the error is what was written before the failing write, which lets a guest retry the rest.
    let put = |data: &[u8]| -> std::io::Result<()> {
        let mut ctx = ctx.borrow_mut();
        let sink = if fd == FD_STDERR { &mut ctx.stderr } else { &mut ctx.stdout };
        sink.write(fd, data)
    };
    let mut total: u32 = 0;
    let mut pending: Vec<u8> = Vec::new();
    let mut failed = None;
    for (ptr, len) in vecs {
        let Some(bytes) = c.read(MEM, u64::from(ptr), len as usize) else {
            break; // checked above
        };
        if !pending.is_empty() && (bytes.len() >= fs::BOUNCE || pending.len() + bytes.len() > fs::BOUNCE) {
            if let Err(e) = put(&pending) {
                failed = Some(e);
                break;
            }
            total = total.saturating_add(pending.len() as u32);
            pending.clear();
        }
        if bytes.len() >= fs::BOUNCE {
            if let Err(e) = put(bytes) {
                failed = Some(e);
                break;
            }
            total = total.saturating_add(len);
        } else {
            pending.extend_from_slice(bytes);
        }
    }
    if failed.is_none() && !pending.is_empty() {
        match put(&pending) {
            Ok(()) => total = total.saturating_add(pending.len() as u32),
            Err(e) => failed = Some(e),
        }
    }
    if let Some(e) = failed {
        let code = crate::wasi::fs::errno_for(&e);
        if write_u32(c, nwritten, total).is_none() {
            return errno(results, ERRNO_FAULT);
        }
        return errno(results, code);
    }
    if write_u32(c, nwritten, total).is_none() {
        return errno(results, ERRNO_FAULT);
    }
    errno(results, ERRNO_SUCCESS)
}

/// `fd_read(0, …)` with [`WasiCtx::inherit_stdin`]: ONE read of the host's stdin, straight into the first
/// non-empty iovec (C56). One read, not one per iovec: a second would block an interactive guest that
/// already has its line. Into guest memory directly, so the guest's lengths size no host buffer, and
/// a bad pointer is refused (FAULT) BEFORE anything is read — no byte is consumed that the guest
/// did not receive. 0 bytes is end-of-file; an interrupted read is retried; any other error is IO.
fn fd_read_live_stdin(c: &mut Caller<'_>, vecs: &[(u32, u32)], nread: u32, results: &mut [Value]) -> Result<(), Trap> {
    use std::io::Read as _;
    let mut total: u32 = 0;
    if let Some(&(ptr, len)) = vecs.iter().find(|&&(_, len)| len != 0) {
        let Some(dst) = c.write(MEM, u64::from(ptr), len as usize) else {
            return errno(results, ERRNO_FAULT);
        };
        let got = loop {
            match std::io::stdin().lock().read(dst) {
                Ok(k) => break k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return errno(results, errno::IO),
            }
        };
        total = u32::try_from(got).unwrap_or(len);
    }
    if write_u32(c, nread, total).is_none() {
        return errno(results, ERRNO_FAULT);
    }
    errno(results, ERRNO_SUCCESS)
}

fn fd_read(
    ctx: &SharedCtx,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let (iovs, n, nread) = (
        arg(args, 1) as u32,
        arg(args, 2) as u32,
        arg(args, 3) as u32,
    );
    if fd != FD_STDIN {
        return errno(results, ERRNO_BADF);
    }
    let Some(vecs) = read_iovecs(c, iovs, n) else {
        return errno(results, ERRNO_FAULT);
    };
    // Every buffer, and the count's slot, is checked before anything is read (C71, C2): a wild one is FAULT with
    // nothing consumed, on the live stdin and the embedder's bytes alike.
    if !slot_ok(c, nread, 4) || vecs.iter().any(|&(ptr, len)| c.write(MEM, u64::from(ptr), len as usize).is_none()) {
        return errno(results, ERRNO_FAULT);
    }
    if ctx.borrow().stdin_inherit {
        return fd_read_live_stdin(c, &vecs, nread, results);
    }
    let mut total: u32 = 0;
    for (ptr, len) in vecs {
        // An EMPTY iovec is not end-of-file — skip it rather than reporting EOF on a stream that
        // still has bytes (the same defect as the file path in `fs.rs`).
        if len == 0 {
            continue;
        }
        let chunk = {
            let ctx = ctx.borrow();
            let start = ctx.stdin_pos.min(ctx.stdin.len());
            let take = (len as usize).min(ctx.stdin.len() - start);
            ctx.stdin[start..start + take].to_vec()
        };
        if chunk.is_empty() {
            break; // EOF
        }
        let Some(dst) = c.write(MEM, u64::from(ptr), chunk.len()) else {
            return errno(results, ERRNO_FAULT);
        };
        dst.copy_from_slice(&chunk);
        // ⚠️ CONSUMED ONLY ONCE THE BYTES ARE SAFELY IN GUEST MEMORY. The position used to move
        // before the write, so a FAULT ate the bytes permanently: the guest retried with a good
        // pointer and got the NEXT chunk, silently losing what it never received.
        ctx.borrow_mut().stdin_pos += chunk.len();
        total = total.saturating_add(chunk.len() as u32);
    }
    if write_u32(c, nread, total).is_none() {
        return errno(results, ERRNO_FAULT);
    }
    errno(results, ERRNO_SUCCESS)
}

/// `args_sizes_get` / `environ_sizes_get`: a count and the total byte size.
fn sizes_get(
    items: &[Vec<u8>],
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (count_ptr, size_ptr) = (arg(args, 0) as u32, arg(args, 1) as u32);
    // Each entry is NUL-terminated in the buffer the guest allocates.
    let total: u32 = items.iter().map(|a| a.len() as u32 + 1).sum();
    if write_u32(c, count_ptr, items.len() as u32).is_none()
        || write_u32(c, size_ptr, total).is_none()
    {
        return errno(results, ERRNO_FAULT);
    }
    errno(results, ERRNO_SUCCESS)
}

/// `args_get` / `environ_get`: a pointer array plus a packed NUL-terminated byte buffer.
fn strings_get(
    items: &[Vec<u8>],
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (ptrs, buf) = (arg(args, 0) as u32, arg(args, 1) as u32);
    let mut cursor = buf;
    for (i, item) in items.iter().enumerate() {
        let Some(slot) = (i as u32).checked_mul(4).and_then(|o| ptrs.checked_add(o)) else {
            return errno(results, ERRNO_FAULT);
        };
        if write_u32(c, slot, cursor).is_none() {
            return errno(results, ERRNO_FAULT);
        }
        let Some(dst) = c.write(MEM, u64::from(cursor), item.len() + 1) else {
            return errno(results, ERRNO_FAULT);
        };
        dst[..item.len()].copy_from_slice(item);
        dst[item.len()] = 0;
        let Some(next) = cursor.checked_add(item.len() as u32 + 1) else {
            return errno(results, ERRNO_FAULT);
        };
        cursor = next;
    }
    errno(results, ERRNO_SUCCESS)
}

// --- linking ------------------------------------------------------------------

/// Build the [`Imports`] a module needs, resolving its declared function imports **by
/// name** — so a guest may declare them in any order and import only what it uses.
///
/// An unknown name links to a stub returning `NOSYS`, so a guest that merely *references* a
/// call it never makes still instantiates.
///
/// # Errors
/// Currently infallible; returns `Result` so future link-time checks (signature matching,
/// preopen validation) can report without a breaking change.
pub fn link(module: &Module, ctx: &SharedCtx) -> Result<Imports, Trap> {
    let mut linker = crate::linker::Linker::new();
    add_to_linker(&mut linker, ctx);
    // A WASI module imports only functions; if it also imports a global or a memory, that
    // is the caller's to supply, and `Linker::resolve` would refuse. Keep the historical
    // behaviour — skip the non-function imports — by resolving the function imports alone, read in
    // place (a deep copy of the whole module did this: ~0.33 ms and ~1 MB a run; efficiency review F3).
    // (`wasmrt wasi` runs preview-1 programs, which import functions only.)
    let store = crate::interp::Store::new();
    linker
        .resolve_imports(&store, module, module.imports.iter().filter(|i| i.ty.kind() == crate::types::ExternKind::Func))
        // Unreachable with a fallback installed — every function import resolves — but
        // mapped rather than unwrapped so a future change cannot turn into a panic.
        .map_err(|_| Trap::MissingImport)
}

/// Register the WASI preview-1 surface on a [`Linker`](crate::linker::Linker).
///
/// **Deliberately a fallback, not a named namespace.** Guests spell the module name
/// `wasi_snapshot_preview1` or `wasi_unstable` depending on their toolchain and vintage,
/// and the CLI's `wasmrt wasi` subcommand has no other host surface to offer — so every
/// function import routes here, and an unrecognised *call* answers `NOSYS` rather than the
/// module failing to instantiate. A guest that merely references a call it never makes
/// still runs; one that actually makes it learns we did not implement it.
///
/// An embedder that wants strict namespace matching should define the surface itself and
/// leave the fallback unset.
pub fn add_to_linker(linker: &mut crate::linker::Linker, ctx: &SharedCtx) {
    let ctx = Rc::clone(ctx);
    linker.define_fallback(move |module, name| dispatcher(&ctx, name, module == "wasi_unstable"));
}

/// The two module names WASI preview 1 is imported under. `wasi_unstable` is the older
/// spelling; toolchains of different vintages emit one or the other.
pub const NAMESPACES: [&str; 2] = ["wasi_snapshot_preview1", "wasi_unstable"];

/// Register WASI preview 1 under its **own namespaces only**, leaving every other import
/// for someone else to define.
///
/// This is the form an embedder wants, and the counterpart to [`add_to_linker`]: with
/// namespaces rather than a fallback, a mistyped `env`-module import is still a link-time
/// error instead of becoming a WASI stub that answers `NOSYS` at runtime.
pub fn define_namespaces(linker: &mut crate::linker::Linker, ctx: &SharedCtx) {
    for ns in NAMESPACES {
        let ctx = Rc::clone(ctx);
        let p0 = ns == "wasi_unstable";
        linker.define_namespace(ns, move |name| dispatcher(&ctx, name, p0));
    }
}

/// One WASI call, bound to its name.
fn dispatcher(ctx: &SharedCtx, name: &str, p0: bool) -> crate::interp::HostFunc {
    let name = String::from(name);
    let c = Rc::clone(ctx);
    crate::linker::host_func(move |caller, args, results| {
        if p0 {
            dispatch_p0(&c, &name, caller, args, results)
        } else {
            dispatch(&c, &name, caller, args, results)
        }
    })
}

/// Route one call a guest imported from `wasi_unstable`, WASI **preview 0** (W18). Preview 0 is preview 1 with
/// three layouts of its own, translated here; everything else is preview 1's call:
/// - `fd_seek`'s `whence`: 0 is `CUR`, 1 `END`, 2 `SET` (preview 1: `SET`, `CUR`, `END`);
/// - a `filestat` is 56 bytes: `nlink` is a u32 at 20, and size and the times follow at 24;
/// - a clock subscription is 56 bytes: an `identifier` (u64) comes before the clock id.
///
/// Checked against wasmtime 51 with `-S preview0` on hand-written guests and on a rustc-built one
/// (`tests/wasi-p0/p0_guest.rs`, run by the CLI test `cli_wasi_preview0.rs`; no libc emits preview 0 any longer).
fn dispatch_p0(
    ctx: &SharedCtx,
    name: &str,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    match name {
        "fd_seek" => {
            let whence = match arg(args, 2) {
                0 => 1,
                1 => 2,
                2 => 0,
                _ => return errno(results, ERRNO_INVAL),
            };
            let mut a = [Value::default(); 4];
            for (i, v) in args.iter().take(4).enumerate() {
                a[i] = *v;
            }
            a[2] = i32_value(whence);
            dispatch(ctx, name, c, &a, results)
        }
        "fd_filestat_get" if ctx.borrow_mut().fds.sock(arg(args, 0)).is_some() => {
            let r = fs::write_type_filestat(c, arg(args, 1) as u32, sock::FILETYPE_SOCKET_STREAM, true);
            errno(results, r.err().unwrap_or(ERRNO_SUCCESS))
        }
        "fd_filestat_get" | "path_filestat_get" if vfs::routes(&ctx.borrow().fds, name, args) => {
            vfs::call(&mut ctx.borrow_mut().fds, name, c, args, results, true)
        }
        "fd_filestat_get" => fs::fd_filestat_get_as(&ctx.borrow().fds, c, args, results, true),
        "path_filestat_get" => fs::path_filestat_get_as(&ctx.borrow().fds, c, args, results, true),
        "poll_oneoff" => poll::poll_oneoff(ctx, c, args, results, poll::Layout::P0),
        _ => dispatch(ctx, name, c, args, results),
    }
}

/// Route one WASI call by name.
fn dispatch(
    ctx: &SharedCtx,
    name: &str,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    match name {
        "proc_exit" => {
            ctx.borrow_mut().exit = Some(arg(args, 0));
            // Unwinds the interpreter; the caller reads the recorded code. Deliberately not
            // a WASI-specific `Trap` variant — the engine stays unaware of WASI.
            Err(Trap::HostTrap)
        }
        // stdio keeps its own path (the sinks live on the context, not in the fd table);
        // anything else is a real file and goes to the filesystem layer.
        "fd_write" if is_stdio(arg(args, 0)) => fd_write(ctx, c, args, results),
        "fd_read" if is_stdio(arg(args, 0)) => fd_read(ctx, c, args, results),
        // A socket fd (W18) has no entry in the file table; these ask the socket table first.
        "fd_write" | "fd_read" if ctx.borrow_mut().fds.sock(arg(args, 0)).is_some() => {
            sock::fd_rw(&mut ctx.borrow_mut().fds, c, args, results, name == "fd_write").unwrap_or(Ok(()))
        }
        "fd_fdstat_get" if ctx.borrow_mut().fds.sock(arg(args, 0)).is_some() => {
            sock::fdstat(&mut ctx.borrow_mut().fds, c, arg(args, 0), arg(args, 1) as u32, results).unwrap_or(Ok(()))
        }
        "fd_filestat_get" if ctx.borrow_mut().fds.sock(arg(args, 0)).is_some() => {
            let r = fs::write_type_filestat(c, arg(args, 1) as u32, sock::FILETYPE_SOCKET_STREAM, false);
            errno(results, r.err().unwrap_or(ERRNO_SUCCESS))
        }
        "fd_fdstat_set_flags" if ctx.borrow_mut().fds.sock(arg(args, 0)).is_some() => {
            let mut ctx = ctx.borrow_mut();
            let r = ctx.fds.sock(arg(args, 0)).map_or(Err(ERRNO_BADF), |s| s.set_flags(arg(args, 1) as u16));
            errno(results, r.err().unwrap_or(ERRNO_SUCCESS))
        }
        // A virtual directory's fds (W19 step 3) have no entry in the file table either: every file and path
        // call that reaches one is answered there, with the same checks.
        _ if vfs::routes(&ctx.borrow().fds, name, args) => {
            vfs::call(&mut ctx.borrow_mut().fds, name, c, args, results, false)
        }
        "sock_accept" => sock::sock_accept(&mut ctx.borrow_mut().fds, c, args, results),
        "sock_recv" => sock::sock_recv(&mut ctx.borrow_mut().fds, c, args, results),
        "sock_send" => sock::sock_send(&mut ctx.borrow_mut().fds, c, args, results),
        "sock_shutdown" => sock::sock_shutdown(&mut ctx.borrow_mut().fds, args, results),
        "poll_oneoff" => poll::poll_oneoff(ctx, c, args, results, poll::Layout::P1),
        "fd_filestat_set_times" => fs::fd_filestat_set_times(&ctx.borrow().fds, args, results),
        "path_filestat_set_times" => fs::path_filestat_set_times(&ctx.borrow().fds, c, args, results),
        "fd_fdstat_set_rights" => fs::fd_fdstat_set_rights(&mut ctx.borrow_mut().fds, args, results),
        // As wasmtime 51 answers them (W18): no preallocation, and no signal is raised. A signal number past
        // preview 1's last (30) is INVAL; wasmtime traps on it, an invalid enum value.
        "fd_allocate" => errno(results, errno::NOTSUP),
        "proc_raise" => errno(results, if (0..=30).contains(&arg(args, 0)) { errno::NOTSUP } else { ERRNO_INVAL }),
        "fd_write" => fs::fd_write_file(&mut ctx.borrow_mut().fds, c, args, results, None),
        "fd_read" => fs::fd_read_file(&mut ctx.borrow_mut().fds, c, args, results, None),
        "fd_pwrite" => {
            let at = args.get(3).map_or(0, |&v| crate::interp::as_i64(v)) as u64;
            fs::fd_write_file(&mut ctx.borrow_mut().fds, c, args, results, Some(at))
        }
        "fd_pread" => {
            let at = args.get(3).map_or(0, |&v| crate::interp::as_i64(v)) as u64;
            fs::fd_read_file(&mut ctx.borrow_mut().fds, c, args, results, Some(at))
        }
        "fd_close" => {
            let fd = arg(args, 0);
            if is_stdio(fd) || ctx.borrow_mut().fds.close(fd) {
                errno(results, ERRNO_SUCCESS)
            } else {
                errno(results, ERRNO_BADF)
            }
        }
        "fd_renumber" => {
            let ok = ctx.borrow_mut().fds.renumber(arg(args, 0), arg(args, 1));
            errno(results, if ok { ERRNO_SUCCESS } else { ERRNO_BADF })
        }
        "fd_seek" => fs::fd_seek(&mut ctx.borrow_mut().fds, c, args, results),
        "fd_tell" => fs::fd_tell(&mut ctx.borrow_mut().fds, c, args, results),
        "fd_fdstat_get" => fs::fd_fdstat_get(&ctx.borrow().fds, c, args, results),
        "fd_filestat_get" => fs::fd_filestat_get(&ctx.borrow().fds, c, args, results),
        "fd_filestat_set_size" => {
            fs::fd_filestat_set_size(&mut ctx.borrow_mut().fds, args, results)
        }
        "fd_readdir" => fs::fd_readdir(&ctx.borrow().fds, c, args, results),
        "fd_prestat_get" => fs::fd_prestat_get(&ctx.borrow().fds, c, args, results),
        "fd_prestat_dir_name" => fs::fd_prestat_dir_name(&ctx.borrow().fds, c, args, results),
        "path_open" => fs::path_open(&mut ctx.borrow_mut().fds, c, args, results),
        "path_create_directory" => fs::path_create_directory(&ctx.borrow().fds, c, args, results),
        "path_remove_directory" => fs::path_remove_directory(&ctx.borrow().fds, c, args, results),
        "path_unlink_file" => fs::path_unlink_file(&ctx.borrow().fds, c, args, results),
        "path_filestat_get" => fs::path_filestat_get(&ctx.borrow().fds, c, args, results),
        "path_readlink" => fs::path_readlink(&ctx.borrow().fds, c, args, results),
        "path_symlink" => fs::path_symlink(&ctx.borrow().fds, c, args, results),
        "path_rename" => fs::path_rename_or_link(&ctx.borrow().fds, c, args, results, false),
        "path_link" => fs::path_rename_or_link(&ctx.borrow().fds, c, args, results, true),
        // ⚠️ `fd_fdstat_set_flags` was in this list, so `fcntl(F_SETFL, O_APPEND)` returned
        // SUCCESS and set nothing: the next write went to offset 0 over the file's contents.
        "fd_fdstat_set_flags" => {
            let (fd, flags) = (arg(args, 0), arg(args, 1) as u16);
            if ctx.borrow_mut().fds.set_flags(fd, flags) {
                errno(results, ERRNO_SUCCESS)
            } else {
                errno(results, ERRNO_BADF)
            }
        }
        // Advisory or already-durable: nothing to do, and reporting success is honest
        // because there is no writeback cache of our own to flush.
        "sched_yield" | "fd_advise" | "fd_sync" | "fd_datasync" => {
            errno(results, ERRNO_SUCCESS)
        }
        "args_sizes_get" => {
            let items = ctx.borrow().args.clone();
            sizes_get(&items, c, args, results)
        }
        "args_get" => {
            let items = ctx.borrow().args.clone();
            strings_get(&items, c, args, results)
        }
        "environ_sizes_get" => {
            let items = ctx.borrow().env.clone();
            sizes_get(&items, c, args, results)
        }
        "environ_get" => {
            let items = ctx.borrow().env.clone();
            strings_get(&items, c, args, results)
        }
        // Each clock by its id (W18): monotonic was the realtime clock before, and the CPU-time clocks answered
        // with it too; they are BADF now, as wasmtime answers them.
        "clock_time_get" | "clock_res_get" => {
            let id = arg(args, 0) as u32;
            let out = arg(args, if name == "clock_time_get" { 2 } else { 1 }) as u32;
            let v = if name == "clock_time_get" { poll::clock_now(id) } else { poll::clock_res(id) };
            match v {
                Ok(v) if write_u64(c, out, v).is_some() => errno(results, ERRNO_SUCCESS),
                Ok(_) => errno(results, ERRNO_FAULT),
                Err(e) => errno(results, e),
            }
        }
        "random_get" => {
            let (buf, len) = (arg(args, 0) as u32, arg(args, 1) as u32);
            // ⚠️ The destination is checked BEFORE the work. This allocated `len` bytes and ran
            // ChaCha20 over them first, so `random_get(0, 0xFFFF_FFFF)` from a one-page guest cost
            // 4 GiB and seconds of keystream to then answer FAULT. Nothing the guest cannot
            // receive is ever generated.
            // The keystream goes straight into guest memory (review of 5.1.2, H-F2): a host buffer of `len` bytes,
            // as large as the guest's memory, aborted the process where the host could not give it.
            let Some(dst) = c.write(MEM, u64::from(buf), len as usize) else {
                return errno(results, ERRNO_FAULT);
            };
            ctx.borrow_mut().rng.fill(dst);
            errno(results, ERRNO_SUCCESS)
        }
        // Everything else — including the whole filesystem surface until it lands — reports
        // NOSYS. The guest sees the errno; nothing is silently wrong.
        _ => errno(results, ERRNO_NOSYS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::Instance;

    /// Assemble, instantiate with WASI linked, and run `_start`.
    fn run_wasi(src: &str, ctx: WasiCtx) -> (SharedCtx, Result<Vec<Value>, Trap>) {
        let bytes = crate::wat::assemble(src.as_bytes()).expect("assemble");
        let md = crate::module::decode(&bytes).expect("decode");
        crate::validate::validate(&md).expect("validate");
        let sh = shared(ctx);
        let imports = link(&md, &sh).expect("link");
        let mut inst = Instance::new_with_imports(md, imports).expect("instantiate");
        let r = inst.invoke("_start", &[]);
        (sh, r)
    }

    fn i32_of(r: &Result<Vec<Value>, Trap>) -> i32 {
        crate::interp::as_i32(r.as_ref().expect("trapped")[0])
    }

    // --- the filesystem, end to end through the real ABI ------------------------
    //
    // The resolver has its own unit tests; these prove the syscalls actually route through
    // it, which is a separate claim. A guest that opens a file by name and writes to it
    // exercises path_open -> walk -> OpenOptions -> fd table -> fd_write in one go.

    /// A guest that `path_open`s `$path` under preopen fd 3 and writes `written!` to it.
    /// Returns the first non-zero errno, negated, or 0 on success.
    fn fs_guest(path: &str, oflags: i32) -> String {
        alloc::format!(
            r#"(module
              (import "wasi_snapshot_preview1" "path_open"
                (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
              (import "wasi_snapshot_preview1" "fd_write"
                (func $write (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 64) "{path}")
              (data (i32.const 96) "written!")
              (func (export "_start") (result i32)
                (local $e i32)
                (local.set $e (call $open
                  (i32.const 3) (i32.const 0) (i32.const 64) (i32.const {len})
                  (i32.const {oflags})
                  (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF)
                  (i32.const 0) (i32.const 0)))
                (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
                (i32.store (i32.const 16) (i32.const 96))
                (i32.store (i32.const 20) (i32.const 8))
                (call $write (i32.load (i32.const 0)) (i32.const 16) (i32.const 1)
                             (i32.const 8))))"#,
            len = path.len(),
        )
    }

    /// `path_open`'s CREAT flag.
    const O_CREAT: i32 = 1;

    #[test]
    fn a_guest_can_create_and_write_a_file_inside_its_preopen() {
        let s = fs::Scratch::new("e2e-write");
        let ctx = WasiCtx::deterministic([7; 32])
            .with_preopen(&s.0, "/sandbox", fs::rights::ALL)
            .expect("preopen");
        let (_, r) = run_wasi(&fs_guest("out.txt", O_CREAT), ctx);
        assert_eq!(i32_of(&r), 0, "the guest reported an errno");
        assert_eq!(
            std::fs::read(s.join("out.txt")).expect("guest should have created it"),
            b"written!"
        );
    }

    #[test]
    fn a_guest_cannot_escape_its_preopen_through_path_open() {
        let outer = fs::Scratch::new("e2e-escape");
        let root = outer.join("sandbox");
        std::fs::create_dir(&root).unwrap();
        let ctx = WasiCtx::deterministic([7; 32])
            .with_preopen(&root, "/sandbox", fs::rights::ALL)
            .expect("preopen");
        let (_, r) = run_wasi(&fs_guest("../escaped.txt", O_CREAT), ctx);
        assert_eq!(
            i32_of(&r),
            -ERRNO_NOTCAPABLE,
            "path_open must refuse to climb out"
        );
        assert!(
            !outer.join("escaped.txt").exists(),
            "the guest wrote OUTSIDE its preopen"
        );
    }

    /// Letter C66, S1 (rsxtk): a directory fd held a host PATH and was contained against that same path, so a
    /// guest re-pointed it by renaming. With a writable preopen holding a real `d/` and a link `l` to a folder
    /// outside: open `d` as a directory fd, rename `d` → `d2`, rename `l` → `d`, then open `secret.txt` through
    /// the fd. 5.0.3 opened the file OUTSIDE the preopen (errno 0); the fd must now be refused.
    #[test]
    fn a_renamed_link_cannot_repoint_an_open_directory_fd_out_of_the_preopen() {
        let outer = fs::Scratch::new("c66-s1");
        let (root, victim) = (outer.join("sandbox"), outer.join("victim"));
        std::fs::create_dir_all(root.join("d")).unwrap();
        std::fs::create_dir(&victim).unwrap();
        std::fs::write(victim.join("secret.txt"), b"SECRETDATA").unwrap();
        // A link the guest did not make (a checked-in symlink, or a junction on Windows, which needs no
        // privilege — rsxtk's reproduction).
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&victim, root.join("l")).is_ok();
        #[cfg(windows)]
        let linked = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("l"))
            .arg(&victim)
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(linked, "could not make the link the test needs");
        let src = r#"(module
          (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "path_rename" (func $ren (param i32 i32 i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 64) "d") (data (i32.const 72) "d2") (data (i32.const 80) "l") (data (i32.const 96) "secret.txt")
          (func (export "_start") (result i32) (local $e i32)
            (local.set $e (call $open (i32.const 3) (i32.const 1) (i32.const 64) (i32.const 1) (i32.const 2)
              (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500)))
            (if (local.get $e) (then (return (i32.sub (i32.const -100) (local.get $e)))))
            (local.set $e (call $ren (i32.const 3) (i32.const 64) (i32.const 1) (i32.const 3) (i32.const 72) (i32.const 2)))
            (if (local.get $e) (then (return (i32.sub (i32.const -200) (local.get $e)))))
            (local.set $e (call $ren (i32.const 3) (i32.const 80) (i32.const 1) (i32.const 3) (i32.const 64) (i32.const 1)))
            (if (local.get $e) (then (return (i32.sub (i32.const -300) (local.get $e)))))
            (call $open (i32.load (i32.const 500)) (i32.const 1) (i32.const 96) (i32.const 10) (i32.const 0)
              (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 504))))"#;
        let ctx = WasiCtx::deterministic([7; 32])
            .with_preopen(&root, "/sandbox", fs::rights::READ_WRITE)
            .expect("preopen");
        let (_, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), ERRNO_NOTCAPABLE, "the re-pointed directory fd opened a file outside the preopen");
    }

    #[test]
    fn a_read_only_preopen_refuses_the_write_and_the_restriction_propagates() {
        let s = fs::Scratch::new("e2e-ro");
        std::fs::write(s.join("out.txt"), b"original").unwrap();
        let ctx = WasiCtx::deterministic([7; 32])
            .with_preopen(&s.0, "/sandbox", fs::rights::READ_ONLY)
            .expect("preopen");
        // The *open* still succeeds: `path_open` intersects the guest's requested rights
        // with what the directory passes down, so it gets a read-only fd rather than an
        // error. The refusal lands one step later, at the write — which is why the guest
        // returns it positively (the negated values are path_open's).
        let (_, r) = run_wasi(&fs_guest("out.txt", 0), ctx);
        assert_eq!(
            i32_of(&r),
            ERRNO_NOTCAPABLE,
            "the write through a read-only preopen should be refused"
        );
        assert_eq!(
            std::fs::read(s.join("out.txt")).unwrap(),
            b"original",
            "a read-only preopen was written through"
        );
    }

    #[test]
    fn with_no_preopen_the_filesystem_is_simply_absent() {
        // The default context grants nothing, so every path call is BADF — there is no
        // ambient authority to fall back on.
        let (_, r) = run_wasi(&fs_guest("anything.txt", O_CREAT), WasiCtx::deterministic([7; 32]));
        assert_eq!(i32_of(&r), -ERRNO_BADF);
    }

    #[test]
    fn a_preopen_reports_its_guest_name_to_the_libc_startup() {
        let s = fs::Scratch::new("e2e-prestat");
        let mut ctx = WasiCtx::deterministic([7; 32]);
        let fd = ctx
            .preopen_dir(&s.0, "/data", fs::rights::ALL)
            .expect("preopen");
        assert_eq!(fd, 3, "preopens start after stdio");
        let src = r#"(module
          (import "wasi_snapshot_preview1" "fd_prestat_get"
            (func $pre (param i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_prestat_dir_name"
            (func $name (param i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (func (export "_start") (result i32)
            (local $e i32)
            (local.set $e (call $pre (i32.const 3) (i32.const 0)))
            (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
            ;; name length lands at offset 4; ask for it, then confirm fd 4 is not a preopen
            (local.set $e (call $name (i32.const 3) (i32.const 32) (i32.load (i32.const 4))))
            (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
            (i32.load (i32.const 4))))"#;
        let (sh, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 5, "/data is five bytes");
        drop(sh);
    }

    #[test]
    fn a_guest_writes_to_stdout() {
        // The classic shape: build an iovec in memory, then fd_write(1, iov, 1, &n).
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
              (func $fd_write (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (data (i32.const 100) "hi\n")
            (func (export "_start")
              (i32.store (i32.const 0) (i32.const 100))
              (i32.store (i32.const 4) (i32.const 3))
              (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))"#;
        let (ctx, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        r.expect("_start trapped");
        assert_eq!(ctx.borrow().stdout(), Some(&b"hi\n"[..]));
    }

    #[test]
    fn fd_write_reports_the_byte_count() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
              (func $fd_write (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (data (i32.const 100) "abcd")
            (func (export "_start") (result i32)
              (i32.store (i32.const 0) (i32.const 100))
              (i32.store (i32.const 4) (i32.const 4))
              (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
              (i32.load (i32.const 8))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert_eq!(i32_of(&r), 4);
    }

    #[test]
    fn stderr_is_a_separate_stream() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
              (func $w (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (data (i32.const 100) "err")
            (func (export "_start")
              (i32.store (i32.const 0) (i32.const 100))
              (i32.store (i32.const 4) (i32.const 3))
              (drop (call $w (i32.const 2) (i32.const 0) (i32.const 1) (i32.const 8)))))"#;
        let (ctx, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        r.expect("_start trapped");
        assert_eq!(ctx.borrow().stderr(), Some(&b"err"[..]));
        assert_eq!(ctx.borrow().stdout(), Some(&b""[..]));
    }

    #[test]
    fn writing_to_a_bad_fd_returns_badf() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
              (func $w (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (call $w (i32.const 42) (i32.const 0) (i32.const 1) (i32.const 8))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert_eq!(i32_of(&r), ERRNO_BADF);
    }

    #[test]
    fn a_wild_pointer_faults_rather_than_aborting_the_host() {
        // The property that matters: a guest passing garbage gets an errno, not a panic.
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write"
              (func $w (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (call $w (i32.const 1) (i32.const 0xfff0) (i32.const 1000) (i32.const 8))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert_eq!(i32_of(&r), ERRNO_FAULT);
    }

    /// Letter C66, H1 (rsxtk): `fd_read` on a file allocated each iovec's LENGTH before checking the guest had
    /// that buffer, so a 4 GiB iovec from a one-page guest allocated 4 GiB (and aborted a host that could not).
    /// It is FAULT now, before any allocation, and the file is not read (5.0.3 read it, then reported FAULT).
    #[test]
    fn a_file_read_into_a_buffer_the_guest_lacks_faults_before_allocating() {
        let s = fs::Scratch::new("c66-h1");
        std::fs::write(s.join("f.txt"), b"data").unwrap();
        let src = r#"(module
          (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 64) "f.txt")
          (func (export "_start") (result i32) (local $e i32)
            (local.set $e (call $open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const 0)
              (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500)))
            (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
            (i32.store (i32.const 16) (i32.const 0))
            (i32.store (i32.const 20) (i32.const 0xFFFFFFFF))
            (local.set $e (call $read (i32.load (i32.const 500)) (i32.const 16) (i32.const 1) (i32.const 8)))
            (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 1000) (local.get $e)))))
            ;; then a real 16-byte buffer: the refused read must not have consumed the file
            (i32.store (i32.const 16) (i32.const 128))
            (i32.store (i32.const 20) (i32.const 16))
            (local.set $e (call $read (i32.load (i32.const 500)) (i32.const 16) (i32.const 1) (i32.const 8)))
            (if (local.get $e) (then (return (i32.add (i32.const 2000) (local.get $e)))))
            (i32.load (i32.const 8))))"#;
        let ctx = WasiCtx::deterministic([7; 32]).with_preopen(&s.0, "/sandbox", fs::rights::READ_ONLY).expect("preopen");
        let (_, r) = run_wasi(src, ctx);
        // FAULT (21) for the wild iovec, then all 4 bytes from the file's start.
        assert_eq!(i32_of(&r), 4, "1000 + errno: the wild read; 2000 + errno: the real one; else the bytes read");
    }

    /// Letter C66, H4: a file write now goes one iovec at a time (the memory side is
    /// `tests/file_write_streams.rs`). What must not change with it: a wild iovec ANYWHERE in the list is FAULT
    /// with nothing written, not a write of the iovecs before it; and several iovecs land in order, counted.
    #[test]
    fn a_file_write_faults_before_writing_and_keeps_its_iovecs_in_order() {
        let s = fs::Scratch::new("c66-h4");
        let src = r#"(module
          (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (data (i32.const 64) "f.txt")
          (data (i32.const 128) "abcXYZ")
          (func (export "_start") (result i32) (local $e i32)
            (local.set $e (call $open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const 1)
              (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500)))
            (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
            ;; "XYZ", then a wild iovec: FAULT, and the good one before it is not written
            (i32.store (i32.const 16) (i32.const 131)) (i32.store (i32.const 20) (i32.const 3))
            (i32.store (i32.const 24) (i32.const 0xFFF0)) (i32.store (i32.const 28) (i32.const 64))
            (local.set $e (call $write (i32.load (i32.const 500)) (i32.const 16) (i32.const 2) (i32.const 8)))
            (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 1000) (local.get $e)))))
            ;; "abc" then "XYZ" then "abc": nine bytes, in order
            (i32.store (i32.const 16) (i32.const 128)) (i32.store (i32.const 20) (i32.const 3))
            (i32.store (i32.const 24) (i32.const 131)) (i32.store (i32.const 28) (i32.const 3))
            (i32.store (i32.const 32) (i32.const 128)) (i32.store (i32.const 36) (i32.const 3))
            (local.set $e (call $write (i32.load (i32.const 500)) (i32.const 16) (i32.const 3) (i32.const 8)))
            (if (local.get $e) (then (return (i32.add (i32.const 2000) (local.get $e)))))
            (i32.load (i32.const 8))))"#;
        let ctx = WasiCtx::deterministic([7; 32]).with_preopen(&s.0, "/sandbox", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 9, "1000 + errno: the wild write; 2000 + errno: the good one; else the count");
        assert_eq!(std::fs::read(s.join("f.txt")).unwrap(), b"abcXYZabc");
    }

    /// Review of 5.1.2 (B-F1, H-F1): file reads and writes move small iovecs through one bounded buffer and a large
    /// one straight to or from guest memory. Mixed in one call, the bytes keep their order both ways, and a read
    /// that meets end of file reports what arrived.
    #[test]
    fn mixed_iovecs_keep_their_bytes_in_order_through_a_file() {
        let s = fs::Scratch::new("review-iov");
        let mut want = b"ab".to_vec();
        want.extend(std::iter::repeat_n(b'Z', 70_000));
        want.extend(b"xyz");
        // the guest's three iovecs: "ab" at 100, 70,000 'Z' at 0x10000, "xyz" at 200
        let iovs = r#"
            (i32.store (i32.const 16) (i32.const 100)) (i32.store (i32.const 20) (i32.const 2))
            (i32.store (i32.const 24) (i32.const 0x10000)) (i32.store (i32.const 28) (i32.const 70000))
            (i32.store (i32.const 32) (i32.const 200)) (i32.store (i32.const 36) (i32.const 3))"#;
        let open = |oflags: i32| {
            alloc::format!(
                r#"(local.set $e (call $open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const {oflags})
                  (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500)))
                (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))"#
            )
        };
        let write = alloc::format!(
            r#"(module
              (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
              (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 3)
              (data (i32.const 64) "f.bin") (data (i32.const 100) "ab") (data (i32.const 200) "xyz")
              (func (export "_start") (result i32) (local $e i32)
                {}
                (memory.fill (i32.const 0x10000) (i32.const 90) (i32.const 70000))
                {iovs}
                (local.set $e (call $write (i32.load (i32.const 500)) (i32.const 16) (i32.const 3) (i32.const 8)))
                (if (local.get $e) (then (return (i32.sub (i32.const -1000) (local.get $e)))))
                (i32.load (i32.const 8))))"#,
            open(1)
        );
        let ctx = WasiCtx::deterministic([7; 32]).with_preopen(&s.0, "/s", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(&write, ctx);
        assert_eq!(i32_of(&r), 70_005, "the count written");
        assert_eq!(std::fs::read(s.join("f.bin")).unwrap(), want, "the bytes, in iovec order");

        // Read it back into the same three iovecs, asking for 70,015 bytes: the file ends at 70,005.
        let read = alloc::format!(
            r#"(module
              (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
              (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 3)
              (data (i32.const 64) "f.bin")
              (func (export "_start") (result i32) (local $e i32)
                {}
                {iovs}
                (i32.store (i32.const 36) (i32.const 13))
                (local.set $e (call $read (i32.load (i32.const 500)) (i32.const 16) (i32.const 3) (i32.const 8)))
                (if (local.get $e) (then (return (i32.sub (i32.const -1000) (local.get $e)))))
                (if (i32.ne (i32.load16_u (i32.const 100)) (i32.const 0x6261)) (then (return (i32.const -1))))
                (if (i32.ne (i32.load8_u (i32.const 0x10000)) (i32.const 90)) (then (return (i32.const -2))))
                (if (i32.ne (i32.load8_u (i32.const 0x2116F)) (i32.const 90)) (then (return (i32.const -3))))
                (if (i32.ne (i32.load8_u (i32.const 202)) (i32.const 122)) (then (return (i32.const -4))))
                (if (i32.ne (i32.load8_u (i32.const 203)) (i32.const 0)) (then (return (i32.const -5))))
                (i32.load (i32.const 8))))"#,
            open(0)
        );
        let ctx = WasiCtx::deterministic([7; 32]).with_preopen(&s.0, "/s", fs::rights::READ_ONLY).expect("preopen");
        let (_, r) = run_wasi(&read, ctx);
        assert_eq!(i32_of(&r), 70_005, "negative: an errno or a byte out of place (-1 ... -5)");
    }

    /// Review of 5.1.2 (hardening re-review): a guest path's length was the guest's, and a 900 MB path cost the
    /// host ~6 GB outside `--max-memory`. A path longer than `fs::PATH_MAX` is now NAMETOOLONG before it is copied,
    /// for `path_open` and for a symlink's target; one at the limit still reaches the walk; one outside memory is
    /// still FAULT.
    #[test]
    fn a_path_longer_than_any_host_takes_is_nametoolong() {
        let s = fs::Scratch::new("review-path");
        let (max, over) = (fs::PATH_MAX, fs::PATH_MAX + 1);
        let src = alloc::format!(
            r#"(module
              (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
              (import "wasi_snapshot_preview1" "path_symlink" (func $symlink (param i32 i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 4)
              (data (i32.const 0x3F100) "l")
              (func $o (param $len i32) (result i32)
                (call $open (i32.const 3) (i32.const 0) (i32.const 0) (local.get $len) (i32.const 0)
                  (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 0x3F000)))
              (func (export "_start") (result i32) (local $e i32)
                (memory.fill (i32.const 0) (i32.const 97) (i32.const {over}))
                (local.set $e (call $o (i32.const {over})))
                (if (i32.ne (local.get $e) (i32.const 37)) (then (return (i32.add (i32.const 1000) (local.get $e)))))
                (local.set $e (call $o (i32.const {max})))
                (if (i32.eq (local.get $e) (i32.const 37)) (then (return (i32.const 2000))))
                (local.set $e (call $o (i32.const 0x7FFFFFFF)))
                (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 3000) (local.get $e)))))
                (local.set $e (call $symlink (i32.const 0) (i32.const {over}) (i32.const 3) (i32.const 0x3F100) (i32.const 1)))
                (if (i32.ne (local.get $e) (i32.const 37)) (then (return (i32.add (i32.const 4000) (local.get $e)))))
                (i32.const 0)))"#
        );
        let ctx = WasiCtx::deterministic([7; 32]).with_preopen(&s.0, "/s", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(&src, ctx);
        assert_eq!(i32_of(&r), 0, "1000 + errno: open over the limit; 2000: at the limit; 3000 + errno: wild; 4000 + errno: symlink");
        assert!(!s.join("l").exists(), "the over-long symlink must not be planted");
    }

    /// Review of 5.1.2, H-F1's sibling on stdout / stderr: each iovec was one write to the sink (stderr is
    /// unbuffered: one host write each) after a copy into a new `Vec`. 4,096 one-byte iovecs now reach the
    /// embedder's writer as ONE write, in order; on 7444f14 they were 4,096 writes. A wild iovec anywhere is FAULT
    /// with nothing written.
    #[test]
    fn small_stdio_iovecs_reach_the_writer_together() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        struct Counting(Arc<AtomicUsize>, Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Counting {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.fetch_add(1, Ordering::Relaxed);
                self.1.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write" (func $w (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (data (i32.const 60000) "abcd")
            (func (export "_start") (result i32) (local $i i32) (local $e i32)
              ;; a wild iovec last: FAULT, and nothing written
              (i32.store (i32.const 0) (i32.const 60000)) (i32.store (i32.const 4) (i32.const 4))
              (i32.store (i32.const 8) (i32.const 0xFFF0)) (i32.store (i32.const 12) (i32.const 64))
              (local.set $e (call $w (i32.const 2) (i32.const 0) (i32.const 2) (i32.const 50000)))
              (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.sub (i32.const -1000) (local.get $e)))))
              ;; 4,096 iovecs of one byte each, cycling through "abcd"
              (loop $l
                (i32.store (i32.mul (local.get $i) (i32.const 8))
                  (i32.add (i32.const 60000) (i32.and (local.get $i) (i32.const 3))))
                (i32.store (i32.add (i32.mul (local.get $i) (i32.const 8)) (i32.const 4)) (i32.const 1))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br_if $l (i32.lt_u (local.get $i) (i32.const 4096))))
              (local.set $e (call $w (i32.const 2) (i32.const 0) (i32.const 4096) (i32.const 50000)))
              (if (local.get $e) (then (return (i32.sub (i32.const -2000) (local.get $e)))))
              (i32.load (i32.const 50000))))"#;
        let (calls, seen) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
        let ctx = WasiCtx::deterministic([0; 32]).with_stderr_writer(Box::new(Counting(calls.clone(), seen.clone())));
        let (_, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 4096, "the count (-1000 - e: the wild call; -2000 - e: the 4,096)");
        assert_eq!(*seen.lock().unwrap(), b"abcd".repeat(1024), "the bytes, in order, and none from the FAULT");
        assert_eq!(calls.load(Ordering::Relaxed), 1, "writes the 4,096 iovecs took");
    }

    /// Letter C71, C2 (rsxtk, on 5.1.2): a wild `nwritten` was found only after the bytes went out, so the guest was
    /// told FAULT (nothing written) when everything was, and a retry wrote twice. The result slot is now checked with
    /// the iovecs: FAULT, nothing written, nothing read from stdin.
    #[test]
    fn a_wild_result_slot_is_fault_before_any_stdio() {
        use std::sync::{Arc, Mutex};
        struct Seen(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Seen {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        // rsxtk's `fw.wat`, then the same for stdin, then a good read: it gets the bytes the FAULT left unread.
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_write" (func $w (param i32 i32 i32 i32) (result i32)))
            (import "wasi_snapshot_preview1" "fd_read" (func $r (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (data (i32.const 16) "written\n")
            (func (export "_start") (result i32) (local $e i32)
              (i32.store (i32.const 0) (i32.const 16)) (i32.store (i32.const 4) (i32.const 8))
              (local.set $e (call $w (i32.const 2) (i32.const 0) (i32.const 1) (i32.const 65534)))
              (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 1000) (local.get $e)))))
              (i32.store (i32.const 0) (i32.const 100)) (i32.store (i32.const 4) (i32.const 3))
              (local.set $e (call $r (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 65534)))
              (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 2000) (local.get $e)))))
              (local.set $e (call $r (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 8)))
              (if (local.get $e) (then (return (i32.add (i32.const 3000) (local.get $e)))))
              (i32.add (i32.mul (i32.load (i32.const 8)) (i32.const 1000)) (i32.load8_u (i32.const 100)))))"#;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let ctx = WasiCtx::deterministic([0; 32]).with_stdin("xyz").with_stderr_writer(Box::new(Seen(seen.clone())));
        let (_, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 3000 + i32::from(b'x'), "1000 + e: the write; 2000 + e / 3000 + e: the reads");
        assert!(seen.lock().unwrap().is_empty(), "nothing reached stderr");
    }

    /// C71, C2 on files, and its siblings: a wild result slot is FAULT before the file is written, read, seeked,
    /// opened, created or truncated, and before an fd enters the table.
    #[test]
    fn a_wild_result_slot_is_fault_before_any_file_effect() {
        let s = fs::Scratch::new("c71-c2");
        let src = r#"(module
          (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_seek" (func $seek (param i32 i64 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "fd_tell" (func $tell (param i32 i32) (result i32)))
          (memory 1)
          (data (i32.const 64) "f.txt") (data (i32.const 128) "abc")
          (func $o (param $out i32) (result i32)
            (call $open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const 1)
              (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (local.get $out)))
          (func (export "_start") (result i32) (local $e i32) (local $fd i32)
            ;; open with O_CREAT and a wild fd slot: FAULT, and no file
            (local.set $e (call $o (i32.const 65534)))
            (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 1000) (local.get $e)))))
            (local.set $e (call $o (i32.const 500)))
            (if (local.get $e) (then (return (i32.add (i32.const 2000) (local.get $e)))))
            (local.set $fd (i32.load (i32.const 500)))
            (i32.store (i32.const 16) (i32.const 128)) (i32.store (i32.const 20) (i32.const 3))
            ;; write with a wild count slot: FAULT, nothing written; then the good write
            (local.set $e (call $write (local.get $fd) (i32.const 16) (i32.const 1) (i32.const 65534)))
            (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 3000) (local.get $e)))))
            (local.set $e (call $write (local.get $fd) (i32.const 16) (i32.const 1) (i32.const 8)))
            (if (local.get $e) (then (return (i32.add (i32.const 4000) (local.get $e)))))
            ;; seek to 0 and read, each with a wild slot: FAULT, and the position stays at 3
            (local.set $e (call $seek (local.get $fd) (i64.const 0) (i32.const 0) (i32.const 65530)))
            (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 5000) (local.get $e)))))
            (local.set $e (call $read (local.get $fd) (i32.const 16) (i32.const 1) (i32.const 65534)))
            (if (i32.ne (local.get $e) (i32.const 21)) (then (return (i32.add (i32.const 6000) (local.get $e)))))
            (local.set $e (call $tell (local.get $fd) (i32.const 600)))
            (if (local.get $e) (then (return (i32.add (i32.const 7000) (local.get $e)))))
            (i32.wrap_i64 (i64.load (i32.const 600)))))"#;
        let ctx = WasiCtx::deterministic([7; 32]).with_preopen(&s.0, "/sandbox", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 3, "the position after one good write; 1000-7000 + errno: which call answered wrongly");
        assert_eq!(std::fs::read(s.join("f.txt")).unwrap(), b"abc", "only the good write reached the file");
    }

    #[test]
    fn stdin_reads_then_reports_eof() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_read"
              (func $r (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (i32.store (i32.const 0) (i32.const 100))
              (i32.store (i32.const 4) (i32.const 64))
              (drop (call $r (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 8)))
              ;; bytes read * 1000 + first byte
              (i32.add (i32.mul (i32.load (i32.const 8)) (i32.const 1000))
                       (i32.load8_u (i32.const 100)))))"#;
        let ctx = WasiCtx::deterministic([0; 32]).with_stdin("hey");
        let (_c, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 3 * 1000 + i32::from(b'h'));
    }

    /// C56: `inherit_stdin` and `with_stdin` replace each other — the last call wins, so a buffer given
    /// after inheriting is what the guest reads (the process's stdin is not touched), and inheriting after
    /// a buffer drops it. (Reading the live stdin itself is the CLI's test, `cli_wasi_stdin.rs`.)
    #[test]
    fn with_stdin_and_inherit_stdin_replace_each_other() {
        let ctx = WasiCtx::deterministic([0; 32]).inherit_stdin().with_stdin("ok");
        assert!(!ctx.stdin_inherit);
        assert_eq!(ctx.stdin, b"ok");
        let ctx = WasiCtx::deterministic([0; 32]).with_stdin("dropped").inherit_stdin();
        assert!(ctx.stdin_inherit);
        assert!(ctx.stdin.is_empty());
    }

    #[test]
    fn args_are_visible_to_the_guest() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "args_sizes_get"
              (func $sizes (param i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (drop (call $sizes (i32.const 0) (i32.const 4)))
              (i32.add (i32.mul (i32.load (i32.const 0)) (i32.const 1000))
                       (i32.load (i32.const 4)))))"#;
        let ctx = WasiCtx::deterministic([0; 32]).with_args(["prog", "ab"]);
        let (_c, r) = run_wasi(src, ctx);
        // 2 args; bytes = "prog\0" (5) + "ab\0" (3) = 8.
        assert_eq!(i32_of(&r), 2 * 1000 + 8);
    }

    #[test]
    fn args_get_writes_pointers_and_nul_terminated_bytes() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "args_get"
              (func $get (param i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (drop (call $get (i32.const 0) (i32.const 64)))
              (i32.add (i32.mul (i32.load (i32.const 0)) (i32.const 1000))
                       (i32.load8_u (i32.const 64)))))"#;
        let ctx = WasiCtx::deterministic([0; 32]).with_args(["hi"]);
        let (_c, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 64 * 1000 + i32::from(b'h'));
    }

    #[test]
    fn environ_round_trips() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "environ_sizes_get"
              (func $sizes (param i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (drop (call $sizes (i32.const 0) (i32.const 4)))
              (i32.load (i32.const 4))))"#;
        let ctx = WasiCtx::deterministic([0; 32]).with_env([("A", "b")]);
        let (_c, r) = run_wasi(src, ctx);
        assert_eq!(i32_of(&r), 4); // "A=b\0"
    }

    #[test]
    fn random_get_fills_the_buffer() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "random_get"
              (func $rand (param i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (drop (call $rand (i32.const 0) (i32.const 16)))
              (i32.or (i32.load (i32.const 0))
                      (i32.or (i32.load (i32.const 4))
                              (i32.or (i32.load (i32.const 8)) (i32.load (i32.const 12)))))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([5; 32]));
        assert_ne!(i32_of(&r), 0);
    }

    #[test]
    fn clock_time_get_is_nonzero() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "clock_time_get"
              (func $now (param i32 i64 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (drop (call $now (i32.const 0) (i64.const 0) (i32.const 0)))
              (i32.or (i32.load (i32.const 0)) (i32.load (i32.const 4)))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert_ne!(i32_of(&r), 0);
    }

    #[test]
    fn proc_exit_records_the_code_and_stops_the_guest() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (call $exit (i32.const 3))
              (i32.const 99)))"#;
        let (ctx, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert!(r.is_err(), "proc_exit must stop execution");
        assert_eq!(ctx.borrow().exit_code(), Some(3));
    }

    /// A writer must not take these away from every `WasiCtx` (it did once, unreleased: `OutputWriter`'s bounds).
    #[test]
    fn a_wasi_ctx_stays_send_sync_and_unwind_safe() {
        fn holds<T: Send + Sync + std::panic::UnwindSafe + std::panic::RefUnwindSafe>() {}
        holds::<WasiCtx>();
    }

    #[test]
    fn an_unimplemented_call_reports_nosys() {
        // Not a trap: the guest sees the errno and can cope, which is what real hosts do.
        // (This used `path_open` until the filesystem landed, then `sock_accept` until W18 completed preview 1:
        // now only a name no preview defines is unimplemented.)
        let src = r#"(module
            (import "wasi_snapshot_preview1" "sock_open"
              (func $a (param i32 i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (call $a (i32.const 0) (i32.const 0) (i32.const 0))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert_eq!(i32_of(&r), ERRNO_NOSYS);
    }

    #[test]
    fn a_preopen_probe_reports_badf_so_libc_stops_asking() {
        let src = r#"(module
            (import "wasi_snapshot_preview1" "fd_prestat_get"
              (func $p (param i32 i32) (result i32)))
            (memory 1)
            (func (export "_start") (result i32)
              (call $p (i32.const 3) (i32.const 0))))"#;
        let (_c, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        assert_eq!(i32_of(&r), ERRNO_BADF);
    }

    #[test]
    fn imports_may_be_declared_in_any_order() {
        // `link` resolves BY NAME, so declaration order is the guest's business — the
        // positional Imports vector is built to match whatever order it chose.
        let src = r#"(module
            (import "wasi_snapshot_preview1" "random_get" (func $r (param i32 i32) (result i32)))
            (import "wasi_snapshot_preview1" "fd_write"
              (func $w (param i32 i32 i32 i32) (result i32)))
            (memory 1)
            (data (i32.const 100) "ok")
            (func (export "_start")
              (i32.store (i32.const 0) (i32.const 100))
              (i32.store (i32.const 4) (i32.const 2))
              (drop (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))"#;
        let (ctx, r) = run_wasi(src, WasiCtx::deterministic([0; 32]));
        r.expect("_start trapped");
        assert_eq!(ctx.borrow().stdout(), Some(&b"ok"[..]));
    }

    // --- W18: the rest of preview 1, and preview 0 -------------------------------------------------------
    //
    // Each answer below was measured against wasmtime 51 on 2026-12-17 (`cmem/interop-*.md`, contract v54),
    // except sockets, which wasmtime 51 no longer offers.

    /// A guest that checks each `(call, expected errno)` in turn and returns 0, or `1000 * step + errno` at the
    /// first that answered otherwise.
    fn errno_steps(imports: &str, data: &str, steps: &[(&str, i32)]) -> String {
        let mut body = String::new();
        for (i, (call, want)) in steps.iter().enumerate() {
            body.push_str(&alloc::format!(
                "(local.set $e {call}) (if (i32.ne (local.get $e) (i32.const {want})) (then (return (i32.add (i32.const {}) (local.get $e)))))\n",
                (i + 1) * 1000
            ));
        }
        alloc::format!("(module {imports} (memory (export \"memory\") 1) {data} (func (export \"_start\") (result i32) (local $e i32) (local $fd i32) {body} (i32.const 0)))")
    }

    const P1: &str = "wasi_snapshot_preview1";

    fn imp(ns: &str, name: &str, params: &str) -> String {
        alloc::format!("(import \"{ns}\" \"{name}\" (func ${name} (param {params}) (result i32)))")
    }

    #[test]
    fn set_times_sets_what_was_asked_and_refuses_a_contradiction() {
        let s = fs::Scratch::new("w18-times");
        std::fs::write(s.join("t.txt"), b"x").unwrap();
        let imports = [
            imp(P1, "path_open", "i32 i32 i32 i32 i32 i64 i64 i32 i32"),
            imp(P1, "fd_filestat_set_times", "i32 i64 i64 i32"),
            imp(P1, "path_filestat_set_times", "i32 i32 i32 i32 i64 i64 i32"),
        ]
        .concat();
        let open = "(call $path_open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const 0) (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500))";
        let src = errno_steps(
            &imports,
            "(data (i32.const 64) \"t.txt\")",
            &[
                (open, 0),
                // mtime set exactly (MTIM), through the fd
                ("(call $fd_filestat_set_times (i32.load (i32.const 500)) (i64.const 0) (i64.const 1000000000000000000) (i32.const 4))", 0),
                // a time and "now" for the same field: INVAL, as wasmtime answers
                ("(call $fd_filestat_set_times (i32.load (i32.const 500)) (i64.const 0) (i64.const 0) (i32.const 3))", 28),
                // atime set exactly (ATIM), through the path
                ("(call $path_filestat_set_times (i32.const 3) (i32.const 1) (i32.const 64) (i32.const 5) (i64.const 500000000000000000) (i64.const 0) (i32.const 1))", 0),
                // a stream has no times to set: BADF, as wasmtime answers
                ("(call $fd_filestat_set_times (i32.const 1) (i64.const 0) (i64.const 0) (i32.const 8))", 8),
            ],
        );
        let ctx = WasiCtx::deterministic([1; 32]).with_preopen(&s.0, "/", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(&src, ctx);
        assert_eq!(i32_of(&r), 0, "1000 * step + errno: the step that answered wrongly");
        let m = std::fs::metadata(s.join("t.txt")).unwrap();
        let secs = |t: std::time::SystemTime| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(secs(m.modified().unwrap()), 1_000_000_000, "mtime");
        assert_eq!(secs(m.accessed().unwrap()), 500_000_000, "atime");
    }

    #[test]
    fn rights_only_narrow_and_the_narrowed_fd_is_held_to_them() {
        let s = fs::Scratch::new("w18-rights");
        let imports = [
            imp(P1, "path_open", "i32 i32 i32 i32 i32 i64 i64 i32 i32"),
            imp(P1, "fd_fdstat_set_rights", "i32 i64 i64"),
            imp(P1, "fd_write", "i32 i32 i32 i32"),
        ]
        .concat();
        let src = errno_steps(
            &imports,
            "(data (i32.const 64) \"r.txt\") (data (i32.const 16) \"\\80\\00\\00\\00\\01\\00\\00\\00\")",
            &[
                ("(call $path_open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const 1) (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500))", 0),
                ("(call $fd_write (i32.load (i32.const 500)) (i32.const 16) (i32.const 1) (i32.const 8))", 0),
                // narrow to FD_READ alone
                ("(call $fd_fdstat_set_rights (i32.load (i32.const 500)) (i64.const 2) (i64.const 0))", 0),
                ("(call $fd_write (i32.load (i32.const 500)) (i32.const 16) (i32.const 1) (i32.const 8))", 76),
                // widening back is refused
                ("(call $fd_fdstat_set_rights (i32.load (i32.const 500)) (i64.const 0x1FFFFFFF) (i64.const 0))", 76),
                // a stream's rights are fixed: NOTSUP
                ("(call $fd_fdstat_set_rights (i32.const 1) (i64.const 0) (i64.const 0))", 58),
                ("(call $fd_fdstat_set_rights (i32.const 99) (i64.const 0) (i64.const 0))", 8),
            ],
        );
        let ctx = WasiCtx::deterministic([1; 32]).with_preopen(&s.0, "/", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(&src, ctx);
        assert_eq!(i32_of(&r), 0, "1000 * step + errno: the step that answered wrongly");
    }

    #[test]
    fn raise_allocate_and_the_clocks_answer_as_wasmtime_does() {
        let imports = [
            imp(P1, "proc_raise", "i32"),
            imp(P1, "fd_allocate", "i32 i64 i64"),
            imp(P1, "clock_time_get", "i32 i64 i32"),
            imp(P1, "clock_res_get", "i32 i32"),
        ]
        .concat();
        let src = errno_steps(
            &imports,
            "",
            &[
                ("(call $proc_raise (i32.const 9))", 58),
                ("(call $proc_raise (i32.const 99))", 28),
                ("(call $fd_allocate (i32.const 1) (i64.const 0) (i64.const 1))", 58),
                ("(call $clock_time_get (i32.const 1) (i64.const 0) (i32.const 100))", 0),
                ("(call $clock_time_get (i32.const 1) (i64.const 0) (i32.const 108))", 0),
                // monotonic: the second reading is never before the first
                ("(i64.lt_u (i64.load (i32.const 108)) (i64.load (i32.const 100)))", 0),
                ("(call $clock_time_get (i32.const 2) (i64.const 0) (i32.const 100))", 8),
                ("(call $clock_res_get (i32.const 3) (i32.const 100))", 8),
                ("(call $clock_time_get (i32.const 9) (i64.const 0) (i32.const 100))", 28),
            ],
        );
        let (_, r) = run_wasi(&src, WasiCtx::deterministic([1; 32]));
        assert_eq!(i32_of(&r), 0, "1000 * step + errno: the step that answered wrongly");
    }

    /// A preview-1 clock subscription at `at`: relative `timeout` ns on the monotonic clock.
    fn clock_sub(at: u32, userdata: u64, timeout: u64) -> String {
        alloc::format!(
            "(i64.store (i32.const {at}) (i64.const {userdata})) (i32.store8 (i32.const {}) (i32.const 0)) \
             (i32.store (i32.const {}) (i32.const 1)) (i64.store (i32.const {}) (i64.const {timeout})) \
             (i32.store16 (i32.const {}) (i32.const 0))",
            at + 8,
            at + 16,
            at + 24,
            at + 40
        )
    }

    #[test]
    fn poll_reports_the_first_clock_due_and_checks_every_slot_before_waiting() {
        let imports = imp(P1, "poll_oneoff", "i32 i32 i32 i32");
        let subs = alloc::format!("{} {}", clock_sub(1024, 1, 1_000_000), clock_sub(1072, 2, 60_000_000_000));
        let stdout_write = "(i64.store (i32.const 1120) (i64.const 3)) (i32.store8 (i32.const 1128) (i32.const 2)) (i32.store (i32.const 1136) (i32.const 1))";
        let bad_fd = "(i64.store (i32.const 1168) (i64.const 4)) (i32.store8 (i32.const 1176) (i32.const 1)) (i32.store (i32.const 1184) (i32.const 77))";
        let src = errno_steps(
            &imports,
            "",
            &[
                (&alloc::format!("(block (result i32) {subs} (call $poll_oneoff (i32.const 1024) (i32.const 2048) (i32.const 2) (i32.const 300)))"), 0),
                ("(i32.load (i32.const 300))", 1),
                ("(i32.wrap_i64 (i64.load (i32.const 2048)))", 1),
                // no subscription: INVAL
                ("(call $poll_oneoff (i32.const 1024) (i32.const 2048) (i32.const 0) (i32.const 300))", 28),
                // a wild count slot: FAULT at once, never the 60 s wait
                ("(call $poll_oneoff (i32.const 1072) (i32.const 2048) (i32.const 1) (i32.const 65534))", 21),
                // stdout is ready to write, at once, ahead of the 60 s clock
                (&alloc::format!("(block (result i32) {stdout_write} (call $poll_oneoff (i32.const 1072) (i32.const 2048) (i32.const 2) (i32.const 300)))"), 0),
                ("(i32.load (i32.const 300))", 1),
                ("(i32.load8_u (i32.const 2058))", 2),
                // an fd that is not open fails the whole call: BADF, as wasmtime answers
                (&alloc::format!("(block (result i32) {bad_fd} (call $poll_oneoff (i32.const 1120) (i32.const 2048) (i32.const 2) (i32.const 300)))"), 8),
            ],
        );
        let t = std::time::Instant::now();
        let (_, r) = run_wasi(&src, WasiCtx::deterministic([1; 32]));
        assert_eq!(i32_of(&r), 0, "1000 * step + errno: the step that answered wrongly");
        assert!(t.elapsed() < std::time::Duration::from_secs(20), "no call waited for the 60 s clock");
    }

    #[test]
    fn preview_0_has_its_own_seek_filestat_and_subscription_layouts() {
        let s = fs::Scratch::new("w18-p0");
        let p0 = "wasi_unstable";
        let imports = [
            imp(p0, "path_open", "i32 i32 i32 i32 i32 i64 i64 i32 i32"),
            imp(p0, "fd_write", "i32 i32 i32 i32"),
            imp(p0, "fd_seek", "i32 i64 i32 i32"),
            imp(p0, "fd_filestat_get", "i32 i32"),
            imp(p0, "poll_oneoff", "i32 i32 i32 i32"),
        ]
        .concat();
        // preview 0's clock subscription: the clock id at 24 (after an identifier at 16), the timeout at 32
        let sub = "(i64.store (i32.const 2048) (i64.const 99)) (i32.store8 (i32.const 2056) (i32.const 0)) \
                   (i64.store (i32.const 2064) (i64.const 12345)) (i32.store (i32.const 2072) (i32.const 1)) \
                   (i64.store (i32.const 2080) (i64.const 1000000)) (i32.store16 (i32.const 2096) (i32.const 0))";
        let src = errno_steps(
            &imports,
            "(data (i32.const 64) \"g.txt\") (data (i32.const 128) \"0123456789\")",
            &[
                ("(call $path_open (i32.const 3) (i32.const 0) (i32.const 64) (i32.const 5) (i32.const 1) (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 500))", 0),
                ("(block (result i32) (i32.store (i32.const 16) (i32.const 128)) (i32.store (i32.const 20) (i32.const 10)) (call $fd_write (i32.load (i32.const 500)) (i32.const 16) (i32.const 1) (i32.const 8)))", 0),
                // whence 2 is SET in preview 0, 0 is CUR, 1 is END
                ("(call $fd_seek (i32.load (i32.const 500)) (i64.const 3) (i32.const 2) (i32.const 512))", 0),
                ("(i32.wrap_i64 (i64.load (i32.const 512)))", 3),
                ("(call $fd_seek (i32.load (i32.const 500)) (i64.const 2) (i32.const 0) (i32.const 512))", 0),
                ("(i32.wrap_i64 (i64.load (i32.const 512)))", 5),
                ("(call $fd_seek (i32.load (i32.const 500)) (i64.const -1) (i32.const 1) (i32.const 512))", 0),
                ("(i32.wrap_i64 (i64.load (i32.const 512)))", 9),
                // a 56-byte filestat: the size at 24, and the 8 bytes after it untouched
                ("(block (result i32) (i64.store (i32.const 1080) (i64.const 4242)) (call $fd_filestat_get (i32.load (i32.const 500)) (i32.const 1024)))", 0),
                ("(i32.wrap_i64 (i64.load (i32.const 1048)))", 10),
                ("(i32.load (i32.const 1044))", 1),
                ("(i32.wrap_i64 (i64.load (i32.const 1080)))", 4242),
                (&alloc::format!("(block (result i32) {sub} (call $poll_oneoff (i32.const 2048) (i32.const 3072) (i32.const 1) (i32.const 600)))"), 0),
                ("(i32.wrap_i64 (i64.load (i32.const 3072)))", 99),
            ],
        );
        let ctx = WasiCtx::deterministic([1; 32]).with_preopen(&s.0, "/", fs::rights::READ_WRITE).expect("preopen");
        let (_, r) = run_wasi(&src, ctx);
        assert_eq!(i32_of(&r), 0, "1000 * step + errno: the step that answered wrongly");
    }

    #[test]
    fn a_guest_accepts_on_a_host_listener_and_echoes() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = l.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut s = std::net::TcpStream::connect(addr).expect("connect");
            s.write_all(b"hello").unwrap();
            let mut got = Vec::new();
            s.read_to_end(&mut got).unwrap();
            got
        });
        let imports = [
            imp(P1, "sock_accept", "i32 i32 i32"),
            imp(P1, "sock_recv", "i32 i32 i32 i32 i32 i32"),
            imp(P1, "sock_send", "i32 i32 i32 i32 i32"),
            imp(P1, "sock_shutdown", "i32 i32"),
            imp(P1, "fd_fdstat_get", "i32 i32"),
        ]
        .concat();
        let src = errno_steps(
            &imports,
            "(data (i32.const 400) \"echo:\")",
            &[
                // the listener is fd 3 here (no preopen), a socket stream
                ("(call $fd_fdstat_get (i32.const 3) (i32.const 200))", 0),
                ("(i32.load8_u (i32.const 200))", 6),
                ("(call $sock_accept (i32.const 3) (i32.const 0) (i32.const 300))", 0),
                // WAITALL: all 5 bytes, after "echo:"
                ("(block (result i32) (i32.store (i32.const 500) (i32.const 405)) (i32.store (i32.const 504) (i32.const 5)) \
                  (call $sock_recv (i32.load (i32.const 300)) (i32.const 500) (i32.const 1) (i32.const 2) (i32.const 304) (i32.const 308)))", 0),
                ("(i32.load (i32.const 304))", 5),
                ("(block (result i32) (i32.store (i32.const 504) (i32.const 10)) (i32.store (i32.const 500) (i32.const 400)) \
                  (call $sock_send (i32.load (i32.const 300)) (i32.const 500) (i32.const 1) (i32.const 0) (i32.const 304)))", 0),
                ("(call $sock_shutdown (i32.load (i32.const 300)) (i32.const 3))", 0),
                // the listener has no connection to shut down; stdout is no socket; fd 99 is nothing
                ("(call $sock_shutdown (i32.const 3) (i32.const 3))", 53),
                ("(call $sock_shutdown (i32.const 1) (i32.const 3))", 57),
                ("(call $sock_accept (i32.const 99) (i32.const 0) (i32.const 300))", 8),
            ],
        );
        let (_, r) = run_wasi(&src, WasiCtx::deterministic([1; 32]).with_listener(l));
        assert_eq!(i32_of(&r), 0, "1000 * step + errno: the step that answered wrongly");
        assert_eq!(client.join().unwrap(), b"echo:hello");
    }
}
