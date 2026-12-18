//! The WASI preview-1 **sandboxed filesystem**: the fd table, the rights model, and the
//! path resolver that is the sandbox itself.
//!
//! # The sandbox is the resolver
//!
//! A guest may only name files under a directory the embedder **preopened**. Nothing else
//! enforces that — not the host OS, not `std::fs` — so [`walk`] is the whole boundary. It
//! resolves a guest path **one component at a time**, and the properties that keep a guest
//! inside its preopen hold *by construction*, not by a check that could be forgotten:
//!
//! - the component stack bottoms out at the preopen: `..` pops it but **never below the
//!   bottom**, so climbing out is not rejected — it is unrepresentable;
//! - a **symlink** is followed, but its target is expanded through the *same* loop, so a
//!   link cannot smuggle in components that skip these rules;
//! - an **absolute** symlink target re-bases to the **preopen root**, never the host root;
//! - a component naming a device or the NT namespace (`C:`, `?`, `??`) is refused, as is an
//!   embedded NUL (which would truncate the path at the syscall boundary);
//! - `SYMLINK_MAX` bounds cycles and amplification.
//!
//! # ⚠️ The one divergence from the oracle, and it is a real one
//!
//! wazmrt walks through a stack of **open directory handles**, opening each component
//! `openat`-style relative to the handle it already holds. That pins the inode, which is
//! what makes the walk TOCTOU-safe: an attacker who swaps a directory for a symlink
//! *after* it was checked still loses, because the held handle no longer names the thing
//! they replaced.
//!
//! **Rust's `std` has no dir-relative open.** There is no `openat`, no `O_PATH` handle you
//! can re-open through, on any platform. Reaching one means either a C FFI declaration
//! (`unsafe`, which the safety directive forbids) or `cap-std`/`rustix` (a dependency tree,
//! which the zero-dep decision forbids). All three constraints cannot hold at once, so this
//! port accumulates a **path** rather than handles, and re-resolves it at the syscall.
//!
//! What that costs is precisely bounded: **the escape properties above are unaffected** —
//! they are lexical and hold on the accumulated path exactly as on the handle stack. What
//! is lost is inode pinning, so a **concurrent writer inside the preopen** could swap a
//! component between the walk and the syscall. The guest cannot be that writer (preview 1
//! is single-threaded here), so this needs a *second* process with write access to the
//! sandbox — a threat the embedder controls by choosing what to preopen.
//!
//! `verify_beneath` is the compensating control: after the walk, the resolved path is
//! canonicalized and re-checked against the canonical preopen root, so a swap that *did*
//! land still cannot produce a path outside the sandbox. It closes the escape; it does not
//! close the race. The root it checks against is always the PREOPEN's, kept per fd in the
//! table, never an opened directory fd's own path: the guest can re-point that path itself,
//! by renaming between two of its calls (letter C66, S1, fixed 2026-12-04). `cmem/security-model.md` records this as an open decision — it is the
//! owner's call whether to spend a dependency or an `unsafe` block to close it fully.

use alloc::string::String;
use alloc::vec::Vec;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use super::errno;

/// How many symlinks one resolution may follow before it is called a loop.
const SYMLINK_MAX: u32 = 32;

// --- rights -------------------------------------------------------------------

/// Preview-1 rights bits. Only the ones this layer enforces are named.
pub mod rights {
    pub const FD_DATASYNC: u64 = 1 << 0;
    pub const FD_READ: u64 = 1 << 1;
    pub const FD_SEEK: u64 = 1 << 2;
    pub const FD_FDSTAT_SET_FLAGS: u64 = 1 << 3;
    pub const FD_SYNC: u64 = 1 << 4;
    pub const FD_TELL: u64 = 1 << 5;
    pub const FD_WRITE: u64 = 1 << 6;
    pub const FD_ADVISE: u64 = 1 << 7;
    pub const FD_ALLOCATE: u64 = 1 << 8;
    pub const PATH_CREATE_DIRECTORY: u64 = 1 << 9;
    pub const PATH_CREATE_FILE: u64 = 1 << 10;
    pub const PATH_LINK_SOURCE: u64 = 1 << 11;
    pub const PATH_LINK_TARGET: u64 = 1 << 12;
    pub const PATH_OPEN: u64 = 1 << 13;
    pub const FD_READDIR: u64 = 1 << 14;
    pub const PATH_READLINK: u64 = 1 << 15;
    pub const PATH_RENAME_SOURCE: u64 = 1 << 16;
    pub const PATH_RENAME_TARGET: u64 = 1 << 17;
    pub const PATH_FILESTAT_GET: u64 = 1 << 18;
    pub const PATH_FILESTAT_SET_SIZE: u64 = 1 << 19;
    pub const PATH_FILESTAT_SET_TIMES: u64 = 1 << 20;
    pub const FD_FILESTAT_GET: u64 = 1 << 21;
    pub const FD_FILESTAT_SET_SIZE: u64 = 1 << 22;
    pub const FD_FILESTAT_SET_TIMES: u64 = 1 << 23;
    pub const PATH_SYMLINK: u64 = 1 << 24;
    pub const PATH_REMOVE_DIRECTORY: u64 = 1 << 25;
    pub const PATH_UNLINK_FILE: u64 = 1 << 26;
    pub const POLL_FD_READWRITE: u64 = 1 << 27;

    /// Everything a preopen hands out — the dir's own rights plus what files opened
    /// under it may inherit.
    pub const ALL: u64 = (1 << 29) - 1;

    /// The rights that let a guest *mutate* the filesystem.
    pub const WRITE_MASK: u64 = FD_WRITE
        | FD_ALLOCATE
        | PATH_CREATE_DIRECTORY
        | PATH_CREATE_FILE
        | PATH_LINK_SOURCE
        | PATH_LINK_TARGET
        | PATH_RENAME_SOURCE
        | PATH_RENAME_TARGET
        | PATH_SYMLINK
        | PATH_FILESTAT_SET_TIMES
        | PATH_FILESTAT_SET_SIZE
        | FD_FILESTAT_SET_SIZE
        | FD_FILESTAT_SET_TIMES
        | PATH_REMOVE_DIRECTORY
        | PATH_UNLINK_FILE;

    /// A read-only preopen (`--ro-dir`). `path_open` intersects a new fd's rights with the
    /// directory's *inheriting* rights, so read-only **propagates** down the subtree —
    /// nothing opened beneath a read-only preopen can write either.
    pub const READ_ONLY: u64 = ALL & !WRITE_MASK;

    /// **The default for a read-write preopen (`--dir`): everything except planting symlinks.**
    ///
    /// 🔒 **Owner policy, 2026-08-10.** A guest that is *running a workload* has no business creating
    /// symlinks: composing modules over shared linear memory is the **store's** job (imported
    /// memories are genuinely shared), so nothing in a normal run needs the filesystem to grow new
    /// links. Denying it removes a guest-controlled primitive that a *second* process could later
    /// repoint — which matters precisely because the mid-run swap (TOCTOU) is the residual this
    /// project has accepted and documented.
    ///
    /// Installer-shaped workloads legitimately need it, so it is **opt-in** (`--allow-symlink`),
    /// not unavailable. Deny-by-default with an explicit escape hatch, rather than
    /// grant-by-default with a warning nobody reads.
    ///
    /// Following a **pre-existing** link is unaffected: this right governs *creation* only.
    pub const READ_WRITE: u64 = ALL & !PATH_SYMLINK;
}

/// `oflags` for `path_open`.
pub mod oflags {
    pub const CREAT: u16 = 1 << 0;
    pub const DIRECTORY: u16 = 1 << 1;
    pub const EXCL: u16 = 1 << 2;
    pub const TRUNC: u16 = 1 << 3;
}

/// `fdflags`.
pub mod fdflags {
    pub const APPEND: u16 = 1 << 0;
    pub const DSYNC: u16 = 1 << 1;
    pub const NONBLOCK: u16 = 1 << 2;
    pub const RSYNC: u16 = 1 << 3;
    pub const SYNC: u16 = 1 << 4;
}

/// Preview-1 `filetype`.
pub mod filetype {
    pub const UNKNOWN: u8 = 0;
    pub const DIRECTORY: u8 = 3;
    pub const REGULAR_FILE: u8 = 4;
    pub const SYMBOLIC_LINK: u8 = 7;
}

/// `lookupflags`: whether a final symlink is followed.
pub const LOOKUP_SYMLINK_FOLLOW: u32 = 1 << 0;

// --- the resolver -------------------------------------------------------------

/// Where a walk ended: the directory that contains `name`, and the name itself.
///
/// The walk deliberately stops *before* the final component so the caller can decide what
/// to do with it (open, create, stat-without-following, unlink) — the same split the
/// oracle's `WalkOut` makes.
pub struct Walk {
    /// Host path of the containing directory. Always beneath the preopen root.
    pub dir: PathBuf,
    /// The final component, or `"."` when the path named the directory itself.
    pub name: OsString,
    /// Whether the final component is itself a symlink (it was not followed).
    pub final_is_symlink: bool,
}

impl Walk {
    /// The full host path this walk resolved to.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        if self.name == "." {
            self.dir.clone()
        } else {
            self.dir.join(&self.name)
        }
    }
}

/// True if a symlink target names an absolute location — POSIX root, a Windows separator,
/// or a drive qualifier. Such a target re-bases to the **preopen** root, never the host's.
pub(crate) fn is_absolute_target(t: &[u8]) -> bool {
    match t {
        [] => false,
        [b'/' | b'\\', ..] => true,
        [_, b':', ..] => true,
        _ => false,
    }
}

/// True if a *relative* symlink target lexically climbs above its own directory, tracking
/// depth so an in-sandbox `a/../b` is still allowed.
///
/// The walk already contains such a link at *follow* time, so this is not what keeps the
/// guest in. It exists because `cmem/security-model.md` requires refusing an obviously
/// escaping target **at creation**: otherwise a guest can plant a landmine for the next
/// privileged reader — a host `tar`, `cp -L`, or the next pipeline stage — which is an
/// orchestrator invariant this runtime cannot enforce after the fact.
#[must_use]
pub fn escapes_relative(t: &[u8]) -> bool {
    let mut depth: i64 = 0;
    for seg in t.split(|&c| c == b'/' || c == b'\\') {
        match seg {
            b"" | b"." => {}
            b".." => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => depth += 1,
        }
    }
    false
}

/// Split a path and push its components onto `pending` **reversed**, so that popping the
/// LIFO yields them left to right. Following a symlink pushes its target this way, on top
/// of the remainder — which is exactly why a link's components get the same treatment as
/// the original path's.
fn push_reversed(pending: &mut Vec<Vec<u8>>, path: &[u8]) {
    let comps: Vec<&[u8]> = path.split(|&c| c == b'/' || c == b'\\').collect();
    for c in comps.into_iter().rev() {
        pending.push(c.to_vec());
    }
}

/// A component that must never appear in a guest path: it would name a device, the NT
/// namespace, or truncate the path at the syscall boundary.
pub(crate) fn component_is_forbidden(c: &[u8]) -> bool {
    c.contains(&0) || c.contains(&b':') || c == b"?" || c == b"??"
}

/// Resolve `guest_path` beneath `root`, following symlinks through the component loop.
///
/// `follow_final = false` leaves a final-component symlink unfollowed — what
/// `path_unlink_file`, `path_readlink`, and a stat without `SYMLINK_FOLLOW` need.
///
/// Returns an errno on failure. See the module doc for exactly which properties this
/// guarantees and the one (TOCTOU) that it does not.
///
/// # Errors
/// `NOTCAPABLE` if the path would leave the sandbox, `LOOP` past `SYMLINK_MAX`,
/// `NOTDIR` if an intermediate component is not a directory, or the OS's own errno.
pub fn walk(root: &Path, guest_path: &[u8], follow_final: bool) -> Result<Walk, i32> {
    walk_beneath(root, root, guest_path, follow_final)
}

/// [`walk`] from the directory `root`, with containment checked against `sandbox`, the canonical PREOPEN
/// root `root` was reached from. They differ for a directory fd the guest opened: its `root` is a host
/// PATH, and the guest can re-point that path by renaming (letter C66, S1: rename the opened `d` away and
/// a pre-existing link onto `d`). Checked against `root` itself, the check moved with the path, and the
/// guest read and wrote outside its preopen. Checked against `sandbox`, which no rename can move, the
/// re-pointed fd resolves outside and is refused.
fn walk_beneath(root: &Path, sandbox: &Path, guest_path: &[u8], follow_final: bool) -> Result<Walk, i32> {
    if guest_path.contains(&0) {
        return Err(errno::INVAL);
    }
    // Refuse a forbidden component up front, before touching the filesystem at all. The
    // per-component check below would catch it too, but only once the walk had reached it —
    // which both leaks whether the earlier components exist and makes the refusal depend on
    // filesystem state rather than on the path alone.
    if guest_path
        .split(|&c| c == b'/' || c == b'\\')
        .any(component_is_forbidden)
    {
        return Err(errno::NOTCAPABLE);
    }
    // Components descended into so far. Empty means "at the root"; `..` pops this and can
    // never reach past its bottom, because the root itself is never pushed.
    let mut stack: Vec<OsString> = Vec::new();
    let mut pending: Vec<Vec<u8>> = Vec::new();
    push_reversed(&mut pending, guest_path);
    let mut budget = SYMLINK_MAX;

    while let Some(c) = pending.pop() {
        if c.is_empty() || c == b"." {
            continue;
        }
        if c == b".." {
            // Popping an empty stack would rise above the preopen. There is nothing above
            // it to name, so this is refused rather than clamped.
            if stack.pop().is_none() {
                return Err(errno::NOTCAPABLE);
            }
            continue;
        }
        if component_is_forbidden(&c) {
            return Err(errno::NOTCAPABLE);
        }
        let name = bytes_to_os(&c)?;
        let is_final = pending.is_empty();
        let dir = join_all(root, &stack);
        let probe = dir.join(&name);

        let meta = match std::fs::symlink_metadata(&probe) {
            Ok(m) => m,
            // A missing FINAL component is fine — `path_open` with `O_CREAT` needs exactly
            // this. Anything else is a real error.
            Err(e) if is_final && e.kind() == std::io::ErrorKind::NotFound => {
                verify_beneath(sandbox, &dir)?;
                return Ok(Walk {
                    dir,
                    name,
                    final_is_symlink: false,
                });
            }
            Err(e) => return Err(errno_for(&e)),
        };

        if meta.file_type().is_symlink() && !(is_final && !follow_final) {
            if budget == 0 {
                return Err(errno::LOOP);
            }
            budget -= 1;
            let target = std::fs::read_link(&probe).map_err(|e| errno_for(&e))?;
            let mut t = os_to_bytes(target.as_os_str())?;
            if is_absolute_target(&t) {
                // Absolute means the **preopen** root. Drop everything back to the bottom
                // and strip the whole absolute prefix — a drive qualifier, then any leading
                // separators — so what remains is relative to the root.
                stack.clear();
                if t.len() >= 2 && t[1] == b':' {
                    t.drain(..2);
                }
                while matches!(t.first(), Some(b'/' | b'\\')) {
                    t.remove(0);
                }
            }
            push_reversed(&mut pending, &t);
            continue;
        }

        if is_final {
            verify_beneath(sandbox, &dir)?;
            return Ok(Walk {
                dir,
                name,
                final_is_symlink: meta.file_type().is_symlink(),
            });
        }

        if !meta.is_dir() {
            return Err(errno::NOTDIR);
        }
        stack.push(name);
    }

    // Everything was `.`/`..`, or the path was empty: the walk names the directory itself.
    let dir = join_all(root, &stack);
    verify_beneath(sandbox, &dir)?;
    Ok(Walk {
        dir,
        name: OsString::from("."),
        final_is_symlink: false,
    })
}

fn join_all(root: &Path, stack: &[OsString]) -> PathBuf {
    let mut p = root.to_path_buf();
    for c in stack {
        p.push(c);
    }
    p
}

/// The compensating control for the missing `openat` (see the module doc): canonicalize the
/// resolved directory and confirm it is still beneath the canonical preopen root.
///
/// The component walk already makes escape unrepresentable; this catches the case where a
/// component was **swapped underneath the walk** by another process. It closes the escape,
/// not the race — a swap can still make the syscall touch the wrong file *inside* the
/// sandbox, which is why this is a compensating control and not a fix.
fn verify_beneath(root: &Path, dir: &Path) -> Result<(), i32> {
    let real_root = std::fs::canonicalize(root).map_err(|e| errno_for(&e))?;
    let real_dir = std::fs::canonicalize(dir).map_err(|e| errno_for(&e))?;
    if real_dir.starts_with(&real_root) {
        Ok(())
    } else {
        Err(errno::NOTCAPABLE)
    }
}

/// Reject a path that is not valid for this host's encoding rather than lossily converting
/// it — a lossy conversion would silently name a *different* file.
fn bytes_to_os(b: &[u8]) -> Result<OsString, i32> {
    core::str::from_utf8(b)
        .map(OsString::from)
        .map_err(|_| errno::INVAL)
}

/// The inverse of [`bytes_to_os`], and it refuses for the same reason.
///
/// ⚠️ This was `to_string_lossy`, which replaces anything unrepresentable with `U+FFFD`. A
/// symlink target that is not valid UTF-8 then named a **different path** — `walk` would resolve
/// the replacement text — and `path_readlink` / `fd_readdir` handed the guest a name it could not
/// reopen. Lossy is exactly what `bytes_to_os` next door refuses to be.
fn os_to_bytes(s: &std::ffi::OsStr) -> Result<Vec<u8>, i32> {
    s.to_str()
        .map(|t| t.as_bytes().to_vec())
        .ok_or(errno::INVAL)
}

/// Map a host I/O error to a preview-1 errno.
#[must_use]
pub fn errno_for(e: &std::io::Error) -> i32 {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => errno::NOENT,
        K::PermissionDenied => errno::ACCES,
        K::AlreadyExists => errno::EXIST,
        K::InvalidInput => errno::INVAL,
        K::UnexpectedEof => errno::IO,
        // platform: every ID — the standard library maps each host's own code to these kinds
        // (ENOTDIR / EISDIR / ENOTEMPTY on Linux and macOS — macOS's ENOTEMPTY is 66, Linux's 39 —
        // and ERROR_DIRECTORY / ERROR_DIR_NOT_EMPTY on Windows), so no raw code is compared here.
        // Until 2026-11-23 the raw codes were, and macOS's 66 fell through to `IO` (review I8).
        K::NotADirectory => errno::NOTDIR,
        K::IsADirectory => errno::ISDIR,
        K::DirectoryNotEmpty => errno::NOTEMPTY,
        // EPIPE, as POSIX reports it (contract v47: the guest sees its write fail; it was IO).
        K::BrokenPipe => errno::PIPE,
        // Sockets (W18): a non-blocking call that would wait, and a peer that is gone.
        K::WouldBlock => errno::AGAIN,
        K::NotConnected => errno::NOTCONN,
        K::ConnectionReset => 15,
        K::ConnectionAborted => 13,
        _ => errno::IO,
    }
}

// --- the fd table -------------------------------------------------------------

/// A preopened or opened directory. Holds a host **path**, not a handle — see the module
/// doc for why, and what it costs.
pub struct DirFd {
    pub host: PathBuf,
    /// The guest-visible name, set only on preopens (`fd_prestat_dir_name`).
    pub preopen_name: Option<String>,
    pub rights_base: u64,
    pub rights_inheriting: u64,
}

/// An open regular file.
pub struct FileFd {
    pub file: std::fs::File,
    pub rights_base: u64,
    pub rights_inheriting: u64,
    pub append: bool,
}

/// One guest file descriptor.
pub enum FdEntry {
    Stdin,
    Stdout,
    Stderr,
    Dir(DirFd),
    File(FileFd),
}

impl FdEntry {
    /// The rights this fd carries, or `ALL` for stdio (which the rights model does not
    /// gate — a preview-1 guest expects stdio to just work).
    #[must_use]
    pub fn rights_base(&self) -> u64 {
        match self {
            FdEntry::Dir(d) => d.rights_base,
            FdEntry::File(f) => f.rights_base,
            _ => rights::ALL,
        }
    }

    #[must_use]
    pub fn filetype(&self) -> u8 {
        match self {
            FdEntry::Dir(_) => filetype::DIRECTORY,
            FdEntry::File(_) => filetype::REGULAR_FILE,
            // Preview 1 calls a stdio stream a character device.
            _ => 2,
        }
    }
}

/// The guest's fd table. Slot index *is* the guest fd, so 0/1/2 are stdio; a closed fd
/// leaves a `None` hole that the next open reuses (lowest first, as POSIX promises).
/// The highest file descriptor a guest may name. The fd table is a dense `Vec`, so the NUMBER a
/// guest passes decides how much is allocated — `fd_renumber(3, 2147483646)` asked for two billion
/// slots and killed the host. 64Ki is far above what any guest can actually open (each open fd
/// holds a real OS handle) and bounds the table at a few MiB.
const MAX_FD: usize = 1 << 16;

#[derive(Default)]
pub struct FdTable {
    slots: Vec<Option<FdEntry>>,
    /// For each directory slot, the canonical PREOPEN root it was opened beneath: its own path for a
    /// preopen, its parent's root for a directory `path_open` handed out. Every use of a directory fd is
    /// contained against this, never against the fd's own path, which a rename can re-point (C66, S1).
    /// Parallel to `slots`, and kept here rather than in [`DirFd`] so that public struct is unchanged.
    roots: Vec<Option<PathBuf>>,
    /// The sockets (W18), parallel to `slots`: a socket fd's slot there is `None` and its entry is here, so the
    /// public [`FdEntry`] gains no variant (adding one would break every `match` on it). Every call that can reach
    /// a socket asks [`FdTable::sock`] first.
    socks: Vec<Option<super::sock::Sock>>,
    /// The fds on virtual trees (W19 step 3), parallel to `slots` as `socks` is and for the same reason: a virtual
    /// fd's slot there is `None`, so [`FdEntry`] and [`DirFd`] are unchanged. Every call that can reach one asks
    /// [`FdTable::virt`] first (`vfs::routes`).
    virt: Vec<Option<super::vfs::VFd>>,
}

impl FdTable {
    /// A table with the three standard streams and no preopens.
    #[must_use]
    pub fn new() -> FdTable {
        FdTable {
            slots: alloc::vec![
                Some(FdEntry::Stdin),
                Some(FdEntry::Stdout),
                Some(FdEntry::Stderr)
            ],
            roots: alloc::vec![None, None, None],
            socks: Vec::new(),
            virt: Vec::new(),
        }
    }

    #[must_use]
    pub fn get(&self, fd: i32) -> Option<&FdEntry> {
        usize::try_from(fd).ok().and_then(|i| self.slots.get(i))?.as_ref()
    }

    pub fn get_mut(&mut self, fd: i32) -> Option<&mut FdEntry> {
        usize::try_from(fd)
            .ok()
            .and_then(|i| self.slots.get_mut(i))?
            .as_mut()
    }

    /// Install an entry at the lowest free fd. A directory is its own sandbox root, as a preopen is.
    pub fn insert(&mut self, e: FdEntry) -> i32 {
        let root = match &e {
            FdEntry::Dir(d) => Some(d.host.clone()),
            _ => None,
        };
        self.insert_beneath(e, root)
    }

    /// Install an entry whose containment is `root` (see [`FdTable::roots`]).
    fn insert_beneath(&mut self, e: FdEntry, root: Option<PathBuf>) -> i32 {
        let i = self.free_slot();
        self.slots[i] = Some(e);
        self.roots[i] = root;
        i as i32
    }

    /// The lowest fd neither a file, a directory, a socket nor a virtual fd holds, made to exist in every parallel
    /// table.
    fn free_slot(&mut self) -> usize {
        let taken = |i: usize, s: &Option<FdEntry>| {
            s.is_some() || self.socks.get(i).is_some_and(Option::is_some) || self.virt.get(i).is_some_and(Option::is_some)
        };
        let i = (0..self.slots.len()).find(|&i| !taken(i, &self.slots[i])).unwrap_or(self.slots.len());
        if i == self.slots.len() {
            self.slots.push(None);
        }
        self.roots.resize(self.slots.len(), None);
        self.socks.resize_with(self.slots.len(), || None);
        self.virt.resize_with(self.slots.len(), || None);
        i
    }

    /// Install a virtual fd at the lowest free fd (W19 step 3).
    pub(crate) fn insert_virt(&mut self, v: super::vfs::VFd) -> i32 {
        let i = self.free_slot();
        self.virt[i] = Some(v);
        i as i32
    }

    /// The virtual fd at `fd`, if it is one.
    pub(crate) fn virt(&self, fd: i32) -> Option<&super::vfs::VFd> {
        usize::try_from(fd).ok().and_then(|i| self.virt.get(i))?.as_ref()
    }

    pub(crate) fn virt_mut(&mut self, fd: i32) -> Option<&mut super::vfs::VFd> {
        usize::try_from(fd).ok().and_then(|i| self.virt.get_mut(i))?.as_mut()
    }

    /// Whether any virtual fd is open: when none is, no call looks further (the common case costs one check).
    pub(crate) fn has_virt(&self) -> bool {
        self.virt.iter().any(Option::is_some)
    }

    /// Whether `fd` names anything at all: a file, a directory, a socket or a virtual fd.
    pub(crate) fn is_open(&self, fd: i32) -> bool {
        let Ok(i) = usize::try_from(fd) else { return false };
        self.slots.get(i).is_some_and(Option::is_some)
            || self.socks.get(i).is_some_and(Option::is_some)
            || self.virt.get(i).is_some_and(Option::is_some)
    }

    /// Install a socket at the lowest free fd (W18).
    pub(crate) fn insert_sock(&mut self, s: super::sock::Sock) -> i32 {
        let i = self.free_slot();
        self.socks[i] = Some(s);
        i as i32
    }

    /// The socket at `fd`, if it is one (W18).
    pub(crate) fn sock(&mut self, fd: i32) -> Option<&mut super::sock::Sock> {
        usize::try_from(fd).ok().and_then(|i| self.socks.get_mut(i))?.as_mut()
    }

    /// The sandbox root a directory fd is contained against (see [`FdTable::roots`]).
    fn root(&self, fd: i32) -> Option<&Path> {
        usize::try_from(fd).ok().and_then(|i| self.roots.get(i))?.as_deref()
    }

    /// Close an fd. Returns whether it was open.
    pub fn close(&mut self, fd: i32) -> bool {
        if let Some(s) = usize::try_from(fd).ok().and_then(|i| self.socks.get_mut(i))
            && s.take().is_some()
        {
            return true;
        }
        // A virtual fd: dropping it lets go of its node (freed if nothing else names or holds it).
        if let Some(v) = usize::try_from(fd).ok().and_then(|i| self.virt.get_mut(i))
            && v.take().is_some()
        {
            return true;
        }
        match usize::try_from(fd).ok().and_then(|i| self.slots.get_mut(i)) {
            Some(s @ Some(_)) => {
                *s = None;
                if let Some(r) = usize::try_from(fd).ok().and_then(|i| self.roots.get_mut(i)) {
                    *r = None;
                }
                true
            }
            _ => false,
        }
    }

    /// Apply `fd_fdstat_set_flags` to an open file.
    ///
    /// ⚠️ **`APPEND` is the one that MATTERS here**, and it used to be answered with a bare
    /// SUCCESS alongside the advisory no-ops: a guest that opened a file, set `O_APPEND` and then
    /// wrote **overwrote from offset 0** — and was told the call had worked. The sync flags really
    /// are no-ops (nothing is buffered on our side); `NONBLOCK` is not applicable to a regular
    /// file, and reporting success for it matches what a POSIX host does.
    pub fn set_flags(&mut self, fd: i32, flags: u16) -> bool {
        if let Some(v) = self.virt_mut(fd) {
            v.set_append(flags & fdflags::APPEND != 0);
            return true;
        }
        match self.get_mut(fd) {
            Some(FdEntry::File(f)) => {
                f.append = flags & fdflags::APPEND != 0;
                true
            }
            // A directory or a stdio stream: nothing to set, and nothing was promised.
            Some(_) => true,
            None => false,
        }
    }

    /// Move `from` onto `to`, closing whatever `to` was — `fd_renumber`.
    ///
    /// The target is bounded by `MAX_FD`: the number comes from the guest.
    pub fn renumber(&mut self, from: i32, to: i32) -> bool {
        let (Ok(f), Ok(t)) = (usize::try_from(from), usize::try_from(to)) else {
            return false;
        };
        let is_sock = self.socks.get(f).is_some_and(Option::is_some);
        let is_virt = self.virt.get(f).is_some_and(Option::is_some);
        if f >= self.slots.len() || (self.slots[f].is_none() && !is_sock && !is_virt) {
            return false;
        }
        // ⚠️ A ceiling, because `t` is the guest's number: `fd_renumber(3, 2147483646)` asked for
        // a table of two billion slots and killed the host before any other check ran. A guest
        // cannot hold more fds than it can open, so anything past the ceiling is a bad fd, not a
        // reason to allocate.
        if t > MAX_FD {
            return false;
        }
        if t >= self.slots.len() {
            self.slots.resize_with(t + 1, || None);
        }
        self.roots.resize(self.slots.len(), None);
        self.socks.resize_with(self.slots.len(), || None);
        self.virt.resize_with(self.slots.len(), || None);
        self.slots[t] = self.slots[f].take();
        self.roots[t] = self.roots[f].take();
        self.socks[t] = self.socks[f].take();
        self.virt[t] = self.virt[f].take();
        true
    }

    /// Every open fd, lowest first — `fd_prestat_get` scanning and tests.
    pub fn iter(&self) -> impl Iterator<Item = (i32, &FdEntry)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_ref().map(|e| (i as i32, e)))
    }
}

/// Normalize a preopen's host path once, at registration, so every later walk starts from a
/// canonical root. A relative or symlinked preopen would otherwise make `verify_beneath`
/// compare against the wrong thing.
///
/// # Errors
/// The host's errno if the directory cannot be canonicalized.
pub fn canonical_root(p: &Path) -> Result<PathBuf, i32> {
    let c = std::fs::canonicalize(p).map_err(|e| errno_for(&e))?;
    if c.is_dir() {
        Ok(c)
    } else {
        Err(errno::NOTDIR)
    }
}

/// Whether the walk resolved to the directory itself rather than a named child.
#[must_use]
pub fn is_dot(name: &std::ffi::OsStr) -> bool {
    name == "."
}

/// Whether `p` has any component that is not a plain name — used by tests asserting the
/// walk normalized what it returned.
#[must_use]
pub fn is_normalized(p: &Path) -> bool {
    p.components()
        .all(|c| !matches!(c, Component::ParentDir | Component::CurDir))
}

// --- the syscalls -------------------------------------------------------------
//
// Every call here follows the same three steps, in this order: look the fd up, check the
// rights bit, then walk the path. Rights before resolution matters — a guest must not be
// able to probe what exists under a directory it holds without the matching right.

use super::{arg, errno as err, read_iovecs, slot_ok, write_u32, write_u64, MEM};
use crate::interp::{Caller, Trap, Value};

/// Size of the preview-1 `filestat` struct.
pub(crate) const FILESTAT_LEN: usize = 64;
/// Size of the preview-1 `fdstat` struct.
pub(crate) const FDSTAT_LEN: usize = 24;
/// Size of a `dirent` header, before the name bytes.
pub(crate) const DIRENT_LEN: usize = 24;

/// Write an errno into the result slot.
pub(crate) fn ret(results: &mut [Value], code: i32) -> Result<(), Trap> {
    if let Some(r) = results.first_mut() {
        *r = crate::interp::i32_value(code);
    }
    Ok(())
}

/// The longest guest path, in bytes, that a `path_*` call copies: 128 KiB, more than any host accepts (Windows
/// takes 32,767 UTF-16 units, at most ~96 KiB of UTF-8; Linux and macOS far less), so no path a host could open is
/// refused. Review of 5.1.2: the length was the guest's, and a 900 MB path cost the host ~6 GB, outside
/// `--max-memory`, by its copy and its split into components; on a smaller host that is an abort.
pub(crate) const PATH_MAX: usize = 128 * 1024;

/// Read a guest path (pointer + length, not NUL-terminated): FAULT if it is not in guest memory, NAMETOOLONG if
/// it is longer than [`PATH_MAX`], before anything is copied.
pub(crate) fn read_path(c: &Caller<'_>, ptr: u32, len: u32) -> Result<Vec<u8>, i32> {
    let path = c.read(MEM, u64::from(ptr), len as usize).ok_or(err::FAULT)?;
    if path.len() > PATH_MAX {
        return Err(err::NAMETOOLONG);
    }
    Ok(path.to_vec())
}

/// Look up a directory fd and confirm it carries `need`, then read the guest path.
///
/// Returns the resolved walk, or the errno to report. This is the single funnel every
/// `path_*` call goes through, so the rights check cannot be skipped by adding a call.
fn resolve(
    table: &FdTable,
    c: &Caller<'_>,
    fd: i32,
    need: u64,
    ptr: u32,
    len: u32,
    follow_final: bool,
) -> Result<Walk, i32> {
    let Some(entry) = table.get(fd) else {
        return Err(err::BADF);
    };
    let FdEntry::Dir(d) = entry else {
        return Err(err::NOTDIR);
    };
    if need != 0 && d.rights_base & need != need {
        return Err(err::NOTCAPABLE);
    }
    let path = read_path(c, ptr, len)?;
    let sandbox = table.root(fd).ok_or(err::NOTCAPABLE)?;
    walk_beneath(&d.host, sandbox, &path, follow_final)
}

/// A directory fd's own path, checked to be still beneath its sandbox root — for the calls that use the
/// path itself rather than walking from it (`fd_readdir`, `fd_filestat_get`; C66, S1).
fn contained_dir<'t>(table: &'t FdTable, fd: i32, d: &'t DirFd) -> Result<&'t Path, i32> {
    let sandbox = table.root(fd).ok_or(err::NOTCAPABLE)?;
    verify_beneath(sandbox, &d.host)?;
    Ok(&d.host)
}

pub(crate) fn nanos_of(t: std::io::Result<std::time::SystemTime>) -> u64 {
    t.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos().min(u128::from(u64::MAX)) as u64)
}

fn filetype_of(m: &std::fs::Metadata) -> u8 {
    if m.is_dir() {
        filetype::DIRECTORY
    } else if m.file_type().is_symlink() {
        filetype::SYMBOLIC_LINK
    } else if m.is_file() {
        filetype::REGULAR_FILE
    } else {
        filetype::UNKNOWN
    }
}

/// Serialize a `filestat` into guest memory, in preview 1's layout or, with `p0`, preview 0's (W18).
fn write_filestat(c: &mut Caller<'_>, buf: u32, m: &std::fs::Metadata, p0: bool) -> Result<(), i32> {
    let mut s = [0u8; FILESTAT_LEN];
    // dev(0..8) and ino(8..16) stay zero: preview 1 permits it, and a real inode number is
    // not portably reachable without a platform extension.
    s[16] = filetype_of(m);
    s[24..32].copy_from_slice(&1u64.to_le_bytes()); // nlink
    s[32..40].copy_from_slice(&m.len().to_le_bytes());
    s[40..48].copy_from_slice(&nanos_of(m.accessed()).to_le_bytes());
    s[48..56].copy_from_slice(&nanos_of(m.modified()).to_le_bytes());
    s[56..64].copy_from_slice(&nanos_of(m.created()).to_le_bytes());
    put_filestat(c, buf, &s, p0)
}

/// Copy a preview-1 `filestat` to the guest, re-laid as preview 0's 56 bytes when `p0`.
pub(crate) fn put_filestat(c: &mut Caller<'_>, buf: u32, s: &[u8; FILESTAT_LEN], p0: bool) -> Result<(), i32> {
    let p0s;
    let bytes: &[u8] = if p0 {
        p0s = super::poll::p1_filestat_to_p0(s);
        &p0s
    } else {
        s
    };
    let dst = c.write(MEM, u64::from(buf), bytes.len()).ok_or(err::FAULT)?;
    dst.copy_from_slice(bytes);
    Ok(())
}

/// A `filestat` with only a file type: a stream (2, a character device) or a socket (6).
pub(crate) fn write_type_filestat(c: &mut Caller<'_>, buf: u32, filetype: u8, p0: bool) -> Result<(), i32> {
    let mut s = [0u8; FILESTAT_LEN];
    s[16] = filetype;
    put_filestat(c, buf, &s, p0)
}

// --- fd_* on the table --------------------------------------------------------

pub fn fd_prestat_get(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, buf) = (arg(args, 0), arg(args, 1) as u32);
    // Only a *preopen* answers this. An ordinary opened directory must report BADF, or a
    // libc start-up would keep walking fds forever looking for the end of the preopen list.
    let Some(FdEntry::Dir(DirFd {
        preopen_name: Some(name),
        ..
    })) = table.get(fd)
    else {
        return ret(results, err::BADF);
    };
    let Some(dst) = c.write(MEM, u64::from(buf), 8) else {
        return ret(results, err::FAULT);
    };
    dst.fill(0); // tag 0 = preopentype::dir
    let len = u32::try_from(name.len()).unwrap_or(u32::MAX);
    dst[4..8].copy_from_slice(&len.to_le_bytes());
    ret(results, err::SUCCESS)
}

pub fn fd_prestat_dir_name(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, ptr, len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let Some(FdEntry::Dir(DirFd {
        preopen_name: Some(name),
        ..
    })) = table.get(fd)
    else {
        return ret(results, err::BADF);
    };
    let bytes = name.as_bytes();
    if (len as usize) < bytes.len() {
        return ret(results, err::INVAL);
    }
    let Some(dst) = c.write(MEM, u64::from(ptr), bytes.len()) else {
        return ret(results, err::FAULT);
    };
    dst.copy_from_slice(bytes);
    ret(results, err::SUCCESS)
}

pub fn fd_fdstat_get(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, buf) = (arg(args, 0), arg(args, 1) as u32);
    let Some(e) = table.get(fd) else {
        return ret(results, err::BADF);
    };
    let (ft, base, inheriting, flags) = match e {
        FdEntry::Dir(d) => (
            filetype::DIRECTORY,
            d.rights_base,
            d.rights_inheriting,
            0u16,
        ),
        FdEntry::File(f) => (
            filetype::REGULAR_FILE,
            f.rights_base,
            f.rights_inheriting,
            if f.append { fdflags::APPEND } else { 0 },
        ),
        // A character device is what makes a libc treat stdio as unbuffered/non-seekable.
        _ => (2, rights::ALL, rights::ALL, 0),
    };
    let Some(dst) = c.write(MEM, u64::from(buf), FDSTAT_LEN) else {
        return ret(results, err::FAULT);
    };
    dst.fill(0);
    dst[0] = ft;
    dst[2..4].copy_from_slice(&flags.to_le_bytes());
    dst[8..16].copy_from_slice(&base.to_le_bytes());
    dst[16..24].copy_from_slice(&inheriting.to_le_bytes());
    ret(results, err::SUCCESS)
}

pub fn fd_filestat_get(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    fd_filestat_get_as(table, c, args, results, false)
}

/// [`fd_filestat_get`], in preview 0's layout when `p0` (W18).
pub(crate) fn fd_filestat_get_as(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    p0: bool,
) -> Result<(), Trap> {
    let (fd, buf) = (arg(args, 0), arg(args, 1) as u32);
    let meta = match table.get(fd) {
        Some(FdEntry::File(f)) => {
            if f.rights_base & rights::FD_FILESTAT_GET == 0 {
                return ret(results, err::NOTCAPABLE);
            }
            f.file.metadata()
        }
        Some(FdEntry::Dir(d)) => {
            if d.rights_base & rights::FD_FILESTAT_GET == 0 {
                return ret(results, err::NOTCAPABLE);
            }
            match contained_dir(table, fd, d) {
                Ok(host) => std::fs::metadata(host),
                Err(e) => return ret(results, e),
            }
        }
        // stdio has no file behind it: a character device of length 0.
        Some(_) => return ret(results, write_type_filestat(c, buf, 2, p0).err().unwrap_or(err::SUCCESS)),
        None => return ret(results, err::BADF),
    };
    match meta {
        Ok(m) => match write_filestat(c, buf, &m, p0) {
            Ok(()) => ret(results, err::SUCCESS),
            Err(e) => ret(results, e),
        },
        Err(e) => ret(results, errno_for(&e)),
    }
}

pub fn fd_seek(
    table: &mut FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    use std::io::{Seek, SeekFrom};
    let fd = arg(args, 0);
    let offset = args.get(1).map_or(0, |&v| crate::interp::as_i64(v));
    let (whence, out) = (arg(args, 2) as u8, arg(args, 3) as u32);
    // The new offset's slot is checked before the seek moves anything (C71, C2's sibling).
    if !slot_ok(c, out, 8) {
        return ret(results, err::FAULT);
    }
    let Some(FdEntry::File(f)) = table.get_mut(fd) else {
        // Seeking a directory or a stream is not a thing in preview 1.
        return ret(results, err::SPIPE);
    };
    if f.rights_base & rights::FD_SEEK == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    let from = match whence {
        0 => SeekFrom::Start(offset as u64),
        1 => SeekFrom::Current(offset),
        2 => SeekFrom::End(offset),
        _ => return ret(results, err::INVAL),
    };
    match f.file.seek(from) {
        Ok(pos) => {
            if write_u64(c, out, pos).is_none() {
                return ret(results, err::FAULT);
            }
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, errno_for(&e)),
    }
}

pub fn fd_tell(
    table: &mut FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    use std::io::Seek;
    let (fd, out) = (arg(args, 0), arg(args, 1) as u32);
    let Some(FdEntry::File(f)) = table.get_mut(fd) else {
        return ret(results, err::SPIPE);
    };
    if f.rights_base & rights::FD_TELL == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    match f.file.stream_position() {
        Ok(pos) => {
            if write_u64(c, out, pos).is_none() {
                return ret(results, err::FAULT);
            }
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, errno_for(&e)),
    }
}

/// `fd_read` / `fd_pread` on a real file. `at` is `Some(offset)` for the positional form,
/// which must not disturb the file's own cursor.
pub fn fd_read_file(
    table: &mut FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    at: Option<u64>,
) -> Result<(), Trap> {
    use std::io::{Read, Seek, SeekFrom};
    let (fd, iovs, n, out) = (
        arg(args, 0),
        arg(args, 1) as u32,
        arg(args, 2) as u32,
        arg(args, if at.is_some() { 4 } else { 3 }) as u32,
    );
    let Some(vecs) = read_iovecs(c, iovs, n) else {
        return ret(results, err::FAULT);
    };
    let Some(FdEntry::File(f)) = table.get_mut(fd) else {
        return ret(results, err::BADF);
    };
    if f.rights_base & rights::FD_READ == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    // Every buffer is checked against guest memory BEFORE anything is read or the position moved (letter C66, H1):
    // one the guest does not have is FAULT, and the file is not read at all.
    // The count's slot too (C71, C2): a wild one was found only after the read.
    if !slot_ok(c, out, 4) || vecs.iter().any(|&(ptr, len)| c.write(MEM, u64::from(ptr), len as usize).is_none()) {
        return ret(results, err::FAULT);
    }
    // Positional I/O without a platform extension: save the cursor, move, restore. Doing it
    // by hand keeps this portable and dependency-free, and preview 1 is single-threaded here
    // so nothing can observe the intermediate position.
    let saved = if at.is_some() {
        match f.file.stream_position() {
            Ok(p) => Some(p),
            Err(e) => return ret(results, errno_for(&e)),
        }
    } else {
        None
    };
    if let Some(off) = at
        && let Err(e) = f.file.seek(SeekFrom::Start(off)) {
            return ret(results, errno_for(&e));
        }
    // The bytes go straight into guest memory: an iovec of `BOUNCE` bytes or more is read into itself, and a run of
    // smaller ones shares one read through a `BOUNCE`-byte buffer (review of 5.1.2, B-F1: each iovec had its own
    // host `Vec`, all kept to the end, so N iovecs over one guest buffer held N times it; H-F1: a `read` per iovec).
    // As `readv`: the call ends at end of file or at the first short read; an error after some bytes is the count.
    let mut total = 0usize;
    let mut failed = None;
    let mut bounce: Vec<u8> = Vec::new();
    let mut run: Vec<(u32, usize)> = Vec::new();
    let mut asked = 0usize;
    let mut go = true;
    for (ptr, len) in vecs {
        // The count is a WASI `size` (u32): what may be read stops there rather than wrap.
        let len = (len as usize).min(u32::MAX as usize - asked);
        asked += len;
        if len == 0 {
            continue; // an EMPTY iovec is not end of file (it read as one before 2026-08)
        }
        let run_bytes: usize = run.iter().map(|&(_, l)| l).sum();
        if len >= BOUNCE || run_bytes + len > BOUNCE || run.len() == RUN_MAX {
            go = read_run(&mut f.file, c, &mut run, &mut bounce, &mut total, &mut failed);
            if !go {
                break;
            }
        }
        if len >= BOUNCE {
            let Some(dst) = c.write(MEM, u64::from(ptr), len) else {
                break; // checked above
            };
            go = io_step(f.file.read(dst), len, &mut total, &mut failed);
            if !go {
                break;
            }
        } else {
            run.push((ptr, len));
        }
    }
    if go {
        read_run(&mut f.file, c, &mut run, &mut bounce, &mut total, &mut failed);
    }
    if let (Some(p), Some(_)) = (saved, at) {
        let _ = f.file.seek(SeekFrom::Start(p));
    }
    if let Some(e) = failed {
        return ret(results, errno_for(&e));
    }
    if write_u32(c, out, total as u32).is_none() {
        return ret(results, err::FAULT);
    }
    ret(results, err::SUCCESS)
}

/// File I/O moves a run of small iovecs through one buffer of this many bytes, so neither the host memory nor the
/// number of host calls grows with the iovec count; an iovec this large or larger goes straight to guest memory.
pub(crate) const BOUNCE: usize = 64 * 1024;
/// …and a run holds at most this many iovecs, so its list stays small however short they are.
const RUN_MAX: usize = 1024;

/// One host `read` or `write` that was asked for `want` bytes: adds what moved to `total`. False when the call ends
/// here, as `readv` / `writev` end: a short count or end of file, or an error, which is the call's errno only when
/// nothing has moved yet (after some bytes, the count is the answer).
fn io_step(r: std::io::Result<usize>, want: usize, total: &mut usize, failed: &mut Option<std::io::Error>) -> bool {
    match r {
        Ok(k) => {
            *total += k;
            k == want && k > 0
        }
        Err(e) => {
            if *total == 0 {
                *failed = Some(e);
            }
            false
        }
    }
}

/// Read a run of small iovecs with ONE `read` into `bounce`, then copy what arrived into each in order. Empties
/// `run`; false when the call ends here (see [`io_step`]).
fn read_run(
    file: &mut std::fs::File,
    c: &mut Caller<'_>,
    run: &mut Vec<(u32, usize)>,
    bounce: &mut Vec<u8>,
    total: &mut usize,
    failed: &mut Option<std::io::Error>,
) -> bool {
    use std::io::Read;
    let want: usize = run.iter().map(|&(_, l)| l).sum();
    if want == 0 {
        return true;
    }
    bounce.clear();
    bounce.resize(want, 0);
    let before = *total;
    let go = io_step(file.read(bounce), want, total, failed);
    let mut got = &bounce[..*total - before];
    for &(ptr, len) in run.iter() {
        if got.is_empty() {
            break;
        }
        let k = len.min(got.len());
        if let Some(dst) = c.write(MEM, u64::from(ptr), k) {
            dst.copy_from_slice(&got[..k]);
        }
        got = &got[k..];
    }
    run.clear();
    go
}

/// `fd_write` / `fd_pwrite` on a real file.
pub fn fd_write_file(
    table: &mut FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    at: Option<u64>,
) -> Result<(), Trap> {
    use std::io::{Seek, SeekFrom, Write};
    let (fd, iovs, n, out) = (
        arg(args, 0),
        arg(args, 1) as u32,
        arg(args, 2) as u32,
        arg(args, if at.is_some() { 4 } else { 3 }) as u32,
    );
    let Some(vecs) = read_iovecs(c, iovs, n) else {
        return ret(results, err::FAULT);
    };
    // Every iovec is checked against guest memory BEFORE anything is written, so a wild one is FAULT with the
    // file untouched. The bytes then go to the file through at most a `BOUNCE`-byte buffer: they were gathered
    // into one buffer first (letter C66, H4), so N iovecs over the same 1 MiB made the host allocate N MiB,
    // outside every budget (100,000 of them asked for 100 GiB and aborted the process).
    // The count's slot too (C71, C2): a wild one was found only after the bytes were written.
    if !slot_ok(c, out, 4) || vecs.iter().any(|&(ptr, len)| c.read(MEM, u64::from(ptr), len as usize).is_none()) {
        return ret(results, err::FAULT);
    }
    let Some(FdEntry::File(f)) = table.get_mut(fd) else {
        return ret(results, err::BADF);
    };
    if f.rights_base & rights::FD_WRITE == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    let saved = if at.is_some() {
        match f.file.stream_position() {
            Ok(p) => Some(p),
            Err(e) => return ret(results, errno_for(&e)),
        }
    } else {
        None
    };
    if let Some(off) = at {
        if let Err(e) = f.file.seek(SeekFrom::Start(off)) {
            return ret(results, errno_for(&e));
        }
    } else if f.append
        && let Err(e) = f.file.seek(SeekFrom::End(0)) {
            return ret(results, errno_for(&e));
        }
    // An iovec of `BOUNCE` bytes or more is written straight from guest memory; a run of smaller ones is copied into
    // one `BOUNCE`-byte buffer and written with one `write` (review of 5.1.2, H-F1: a `write` per iovec let 16 M
    // one-byte iovecs hold one call for 22 s). As `writev`: a short write or an error after some bytes ends the
    // call with the count so far; an error before any byte is the call's errno.
    let mut total = 0usize;
    let mut failed = None;
    let mut bounce: Vec<u8> = Vec::new();
    let mut asked = 0usize;
    let mut go = true;
    for (ptr, len) in vecs {
        // The count is a WASI `size` (u32): what may be written stops there rather than wrap.
        let len = (len as usize).min(u32::MAX as usize - asked);
        asked += len;
        if len == 0 {
            continue;
        }
        let Some(b) = c.read(MEM, u64::from(ptr), len) else {
            break; // checked above
        };
        if len >= BOUNCE || bounce.len() + len > BOUNCE {
            go = bounce.is_empty() || io_step(f.file.write(&bounce), bounce.len(), &mut total, &mut failed);
            bounce.clear();
            if !go {
                break;
            }
        }
        if len >= BOUNCE {
            go = io_step(f.file.write(b), len, &mut total, &mut failed);
            if !go {
                break;
            }
        } else {
            bounce.extend_from_slice(b);
        }
    }
    if go && !bounce.is_empty() {
        io_step(f.file.write(&bounce), bounce.len(), &mut total, &mut failed);
    }
    if let (Some(p), Some(_)) = (saved, at) {
        let _ = f.file.seek(SeekFrom::Start(p));
    }
    if let Some(e) = failed {
        return ret(results, errno_for(&e));
    }
    if write_u32(c, out, total as u32).is_none() {
        return ret(results, err::FAULT);
    }
    ret(results, err::SUCCESS)
}

pub fn fd_filestat_set_size(
    table: &mut FdTable,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let size = args.get(1).map_or(0, |&v| crate::interp::as_i64(v)) as u64;
    let Some(FdEntry::File(f)) = table.get_mut(fd) else {
        return ret(results, err::BADF);
    };
    if f.rights_base & rights::FD_FILESTAT_SET_SIZE == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    match f.file.set_len(size) {
        Ok(()) => ret(results, err::SUCCESS),
        Err(e) => ret(results, errno_for(&e)),
    }
}

/// `fstflags`: which times a set-times call sets, and whether to "now" (W18).
pub mod fstflags {
    pub const ATIM: u16 = 1 << 0;
    pub const ATIM_NOW: u16 = 1 << 1;
    pub const MTIM: u16 = 1 << 2;
    pub const MTIM_NOW: u16 = 1 << 3;
}

/// What a set-times call asks for one time: leave it, a given time (ns since the epoch), or now.
#[derive(Clone, Copy)]
pub(crate) enum TimeWant {
    Keep,
    At(u64),
    Now,
}

/// The times a set-times call asks for (access, modification). A time and "now" for the same field, or an unknown
/// flag, is INVAL, as wasmtime 51 answers it; a field with neither flag is left as it is. One rule for a host
/// directory and a virtual one.
pub(crate) fn wanted_times(atim: u64, mtim: u64, flags: u16) -> Result<(TimeWant, TimeWant), i32> {
    use fstflags::{ATIM, ATIM_NOW, MTIM, MTIM_NOW};
    if flags & !0xF != 0 || flags & (ATIM | ATIM_NOW) == ATIM | ATIM_NOW || flags & (MTIM | MTIM_NOW) == MTIM | MTIM_NOW {
        return Err(err::INVAL);
    }
    let pick = |v: u64, set: u16, now: u16| {
        if flags & set != 0 {
            TimeWant::At(v)
        } else if flags & now != 0 {
            TimeWant::Now
        } else {
            TimeWant::Keep
        }
    };
    Ok((pick(atim, ATIM, ATIM_NOW), pick(mtim, MTIM, MTIM_NOW)))
}

/// [`wanted_times`] as the host's `FileTimes`.
fn file_times(atim: u64, mtim: u64, flags: u16) -> Result<std::fs::FileTimes, i32> {
    let (a, m) = wanted_times(atim, mtim, flags)?;
    let now = std::time::SystemTime::now();
    let at = |w: TimeWant| -> Result<Option<std::time::SystemTime>, i32> {
        match w {
            TimeWant::Keep => Ok(None),
            TimeWant::Now => Ok(Some(now)),
            TimeWant::At(n) => {
                std::time::UNIX_EPOCH.checked_add(std::time::Duration::from_nanos(n)).map(Some).ok_or(err::INVAL)
            }
        }
    };
    let mut t = std::fs::FileTimes::new();
    if let Some(a) = at(a)? {
        t = t.set_accessed(a);
    }
    if let Some(m) = at(m)? {
        t = t.set_modified(m);
    }
    Ok(t)
}

/// Set the times of the file or directory at `host`, a path the resolver has already contained. With `follow`
/// false and a symlink there, the LINK's times: Windows opens the reparse point itself; std has no `lutimes` on
/// unix, so there it is NOTSUP rather than the target's times (W18).
fn set_times_at(host: &Path, follow: bool, t: std::fs::FileTimes) -> Result<(), i32> {
    #[cfg(windows)]
    let f = {
        use std::os::windows::fs::OpenOptionsExt;
        // Only the right to change attributes, so a read-only file and a directory both open; BACKUP_SEMANTICS is
        // what lets a directory be opened at all.
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let reparse = if follow { 0 } else { FILE_FLAG_OPEN_REPARSE_POINT };
        std::fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | reparse)
            .open(host)
    };
    #[cfg(not(windows))]
    let f = {
        if !follow && std::fs::symlink_metadata(host).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(err::NOTSUP);
        }
        std::fs::File::open(host)
    };
    f.and_then(|f| f.set_times(t)).map_err(|e| errno_for(&e))
}

pub(crate) fn arg_u64(args: &[Value], i: usize) -> u64 {
    args.get(i).map_or(0, |&v| crate::interp::as_i64(v)) as u64
}

/// `fd_filestat_set_times(fd, atim, mtim, fstflags)` (W18). A stream is BADF, as wasmtime answers it.
pub fn fd_filestat_set_times(table: &FdTable, args: &[Value], results: &mut [Value]) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let (atim, mtim, flags) = (arg_u64(args, 1), arg_u64(args, 2), arg(args, 3) as u16);
    let r = match table.get(fd) {
        Some(e @ (FdEntry::File(_) | FdEntry::Dir(_))) if e.rights_base() & rights::FD_FILESTAT_SET_TIMES == 0 => {
            Err(err::NOTCAPABLE)
        }
        Some(FdEntry::File(f)) => file_times(atim, mtim, flags).and_then(|t| {
            set_file_times(f, t)
        }),
        Some(FdEntry::Dir(d)) => file_times(atim, mtim, flags)
            .and_then(|t| contained_dir(table, fd, d).and_then(|p| set_times_at(p, true, t))),
        Some(_) | None => Err(err::BADF),
    };
    ret(results, r.err().unwrap_or(err::SUCCESS))
}

/// An open file's times, through its handle. On Windows a handle opened only to read cannot change them, so a
/// file the guest opened read-only answers ACCES there (W18); unix needs no right on the handle for this.
fn set_file_times(f: &FileFd, t: std::fs::FileTimes) -> Result<(), i32> {
    f.file.set_times(t).map_err(|e| errno_for(&e))
}

/// `path_filestat_set_times(fd, lookupflags, path, path_len, atim, mtim, fstflags)` (W18).
pub fn path_filestat_set_times(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, follow) = (arg(args, 0), arg(args, 1) as u32 & LOOKUP_SYMLINK_FOLLOW != 0);
    let (ptr, len) = (arg(args, 2) as u32, arg(args, 3) as u32);
    let (atim, mtim, flags) = (arg_u64(args, 4), arg_u64(args, 5), arg(args, 6) as u16);
    let r = resolve(table, c, fd, rights::PATH_FILESTAT_SET_TIMES, ptr, len, follow)
        .and_then(|w| file_times(atim, mtim, flags).and_then(|t| set_times_at(&w.path(), follow, t)));
    ret(results, r.err().unwrap_or(err::SUCCESS))
}

/// `fd_fdstat_set_rights(fd, base, inheriting)` (W18): rights may only be NARROWED, as preview 1 defines it; asking
/// for one the fd does not hold is NOTCAPABLE. A stream's rights are fixed: NOTSUP (wasmtime 51 answers NOTSUP for
/// every fd, as it no longer keeps rights).
pub fn fd_fdstat_set_rights(table: &mut FdTable, args: &[Value], results: &mut [Value]) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let (base, inh) = (arg_u64(args, 1), arg_u64(args, 2));
    let (b, i) = match table.get_mut(fd) {
        Some(FdEntry::File(f)) => (&mut f.rights_base, &mut f.rights_inheriting),
        Some(FdEntry::Dir(d)) => (&mut d.rights_base, &mut d.rights_inheriting),
        Some(_) => return ret(results, err::NOTSUP),
        None => return ret(results, err::BADF),
    };
    if base & !*b != 0 || inh & !*i != 0 {
        return ret(results, err::NOTCAPABLE);
    }
    (*b, *i) = (base, inh);
    ret(results, err::SUCCESS)
}

pub fn fd_readdir(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, buf, buf_len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let cookie = args.get(3).map_or(0, |&v| crate::interp::as_i64(v)) as u64;
    let out = arg(args, 4) as u32;
    let Some(FdEntry::Dir(d)) = table.get(fd) else {
        return ret(results, err::BADF);
    };
    if d.rights_base & rights::FD_READDIR == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    // `.` and `..` come first so a guest walking a tree sees a POSIX-shaped listing. `..`
    // is listed but naming it still cannot leave the preopen — that is the walk's job, not
    // the listing's.
    let mut entries: Vec<(String, u8)> = alloc::vec![
        (String::from("."), filetype::DIRECTORY),
        (String::from(".."), filetype::DIRECTORY),
    ];
    let host = match contained_dir(table, fd, d) {
        Ok(h) => h,
        Err(e) => return ret(results, e),
    };
    match std::fs::read_dir(host) {
        Ok(rd) => {
            for e in rd.flatten() {
                let ft = e.file_type().map_or(filetype::UNKNOWN, |t| {
                    if t.is_dir() {
                        filetype::DIRECTORY
                    } else if t.is_symlink() {
                        filetype::SYMBOLIC_LINK
                    } else {
                        filetype::REGULAR_FILE
                    }
                });
                entries.push((e.file_name().to_string_lossy().into_owned(), ft));
            }
        }
        Err(e) => return ret(results, errno_for(&e)),
    }

    let mut blob: Vec<u8> = Vec::new();
    for (i, (name, ft)) in entries.iter().enumerate().skip(cookie as usize) {
        if blob.len() >= buf_len as usize {
            break;
        }
        let mut hdr = [0u8; DIRENT_LEN];
        // d_next is the cookie to resume *after* this entry.
        hdr[0..8].copy_from_slice(&((i as u64) + 1).to_le_bytes());
        hdr[16..20].copy_from_slice(&(name.len() as u32).to_le_bytes());
        hdr[20] = *ft;
        blob.extend_from_slice(&hdr);
        blob.extend_from_slice(name.as_bytes());
    }
    // A truncated final entry is correct here: the guest sees bufused == buf_len and knows
    // to call again with a bigger buffer.
    blob.truncate(buf_len as usize);
    let Some(dst) = c.write(MEM, u64::from(buf), blob.len()) else {
        return ret(results, err::FAULT);
    };
    dst.copy_from_slice(&blob);
    if write_u32(c, out, blob.len() as u32).is_none() {
        return ret(results, err::FAULT);
    }
    ret(results, err::SUCCESS)
}

// --- path_* -------------------------------------------------------------------

pub fn path_open(
    table: &mut FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let dirfd = arg(args, 0);
    let dirflags = arg(args, 1) as u32;
    let (ptr, len) = (arg(args, 2) as u32, arg(args, 3) as u32);
    let oflag = arg(args, 4) as u16;
    let want_base = args.get(5).map_or(0, |&v| crate::interp::as_i64(v)) as u64;
    let want_inh = args.get(6).map_or(0, |&v| crate::interp::as_i64(v)) as u64;
    let fdflag = arg(args, 7) as u16;
    let out = arg(args, 8) as u32;
    // The new fd's slot is checked before anything is opened, created or truncated (C71, C2's sibling): a wild one
    // was found after the open, which left the file changed and an fd in the table the guest never learned.
    if !slot_ok(c, out, 4) {
        return ret(results, err::FAULT);
    }

    let follow = dirflags & LOOKUP_SYMLINK_FOLLOW != 0;
    let w = match resolve(
        table,
        c,
        dirfd,
        rights::PATH_OPEN,
        ptr,
        len,
        follow,
    ) {
        Ok(w) => w,
        Err(e) => return ret(results, e),
    };
    // 🔒🔒 **THE FINAL COMPONENT IS A SYMLINK AND THE GUEST DID NOT ASK TO FOLLOW ONE.**
    //
    // `walk` deliberately leaves the last component unresolved when `follow_final` is false —
    // that is what `path_unlink_file` and `path_readlink` need, since they act on the LINK. But
    // `path_open` hands the path to the operating system, **and the OS follows it anyway**. The
    // containment check cannot see that: `verify_beneath` is given the CONTAINING directory, so a
    // link inside a preopen pointing anywhere on the host opened its target — a sandbox escape,
    // reachable with `dirflags = 0`.
    //
    // ⚠️ `Walk::final_is_symlink` existed for exactly this and **was read by nothing but a test**:
    // the guard was computed, documented and never consulted (`best-practices.md` §4.1 — a gate
    // that cannot fail is decoration; this one could not even run).
    //
    // `LOOP` is the errno `O_NOFOLLOW` reports, and it is what the guest asked for by leaving
    // `LOOKUP_SYMLINK_FOLLOW` clear. With the flag SET, `walk` resolves the chain itself, inside
    // the sandbox, and `verify_beneath` then covers the result.
    if !follow && w.final_is_symlink {
        return ret(results, err::LOOP);
    }
    // A new fd may never hold more than the directory was willing to pass down. This is
    // what makes a read-only preopen propagate to its whole subtree.
    let Some(FdEntry::Dir(d)) = table.get(dirfd) else {
        return ret(results, err::BADF);
    };
    let base = want_base & d.rights_inheriting;
    let sandbox = table.root(dirfd).map(Path::to_path_buf);
    let inheriting = want_inh & d.rights_inheriting;
    let (creat, excl, trunc, want_dir) = (
        oflag & oflags::CREAT != 0,
        oflag & oflags::EXCL != 0,
        oflag & oflags::TRUNC != 0,
        oflag & oflags::DIRECTORY != 0,
    );
    // Refuse the *intent* to mutate when the right was not passed down, rather than letting
    // the OS refuse later — the guest gets NOTCAPABLE, which says the sandbox declined.
    if (creat || trunc) && d.rights_inheriting & rights::PATH_CREATE_FILE == 0 {
        return ret(results, err::NOTCAPABLE);
    }
    let host = w.path();

    let existing = std::fs::symlink_metadata(&host).ok();
    if want_dir {
        return match existing {
            Some(m) if m.is_dir() => {
                let e = FdEntry::Dir(DirFd {
                    host,
                    preopen_name: None,
                    rights_base: base,
                    rights_inheriting: inheriting,
                });
                let fd = table.insert_beneath(e, sandbox);
                if write_u32(c, out, fd as u32).is_none() {
                    return ret(results, err::FAULT);
                }
                ret(results, err::SUCCESS)
            }
            Some(_) => ret(results, err::NOTDIR),
            None => ret(results, err::NOENT),
        };
    }
    if existing.as_ref().is_some_and(std::fs::Metadata::is_dir) {
        // Opening a directory without O_DIRECTORY: hand back a directory fd anyway, which
        // is what a preview-1 guest doing `open(".")` expects.
        let e = FdEntry::Dir(DirFd {
            host,
            preopen_name: None,
            rights_base: base,
            rights_inheriting: inheriting,
        });
        let fd = table.insert_beneath(e, sandbox);
        if write_u32(c, out, fd as u32).is_none() {
            return ret(results, err::FAULT);
        }
        return ret(results, err::SUCCESS);
    }
    if excl && existing.is_some() {
        return ret(results, err::EXIST);
    }

    let writable = base & (rights::FD_WRITE | rights::FD_ALLOCATE) != 0;
    // ⚠️ `O_TRUNC` without write access was silently DROPPED — the open returned SUCCESS and the
    // file kept its contents, so a guest that truncated before writing quietly appended to old
    // data instead. POSIX leaves `O_RDONLY | O_TRUNC` unspecified, so refusing is allowed and
    // silently ignoring is not (§4.7: prefer a hard error over silent-wrong).
    if trunc && !writable {
        return ret(results, err::INVAL);
    }
    // `O_CREAT` without write access is meaningful in POSIX (and wasmtime creates the file), but
    // Rust's `OpenOptions` refuses `create` without `write`. Create it first, then open it as the
    // guest asked — the rights check above has already established it may.
    if creat && !writable && existing.is_none()
        && let Err(e) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&host)
        {
            return ret(results, errno_for(&e));
        }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(base & rights::FD_READ != 0 || !writable)
        .write(writable)
        .create(creat && writable)
        .create_new(creat && excl && writable)
        .truncate(trunc && writable);
    // A read-only handle on Windows cannot change the file's times, as one can on unix, so a file opened to read
    // with the right to set times also asks for that attribute access (W18); where the host refuses it, the
    // plain read-only open is made, and `fd_filestat_set_times` then answers ACCES.
    #[cfg(windows)]
    let opened = {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_READ: u32 = 0x8000_0000;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        if !writable && base & rights::FD_FILESTAT_SET_TIMES != 0 {
            let mut attr = std::fs::OpenOptions::new();
            attr.access_mode(GENERIC_READ | FILE_WRITE_ATTRIBUTES);
            attr.open(&host).or_else(|_| opts.open(&host))
        } else {
            opts.open(&host)
        }
    };
    #[cfg(not(windows))]
    let opened = opts.open(&host);
    match opened {
        Ok(file) => {
            let e = FdEntry::File(FileFd {
                file,
                rights_base: base,
                rights_inheriting: inheriting,
                append: fdflag & fdflags::APPEND != 0,
            });
            let fd = table.insert(e);
            if write_u32(c, out, fd as u32).is_none() {
                return ret(results, err::FAULT);
            }
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, errno_for(&e)),
    }
}

pub fn path_create_directory(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, ptr, len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    match resolve(
        table,
        c,
        fd,
        rights::PATH_CREATE_DIRECTORY,
        ptr,
        len,
        false,
    ) {
        Ok(w) => match std::fs::create_dir(w.path()) {
            Ok(()) => ret(results, err::SUCCESS),
            Err(e) => ret(results, errno_for(&e)),
        },
        Err(e) => ret(results, e),
    }
}

pub fn path_remove_directory(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, ptr, len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    match resolve(
        table,
        c,
        fd,
        rights::PATH_REMOVE_DIRECTORY,
        ptr,
        len,
        false,
    ) {
        Ok(w) => match std::fs::remove_dir(w.path()) {
            Ok(()) => ret(results, err::SUCCESS),
            Err(e) => ret(results, errno_for(&e)),
        },
        Err(e) => ret(results, e),
    }
}

pub fn path_unlink_file(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, ptr, len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    // `follow_final = false`: unlinking a symlink removes the link, never its target.
    match resolve(table, c, fd, rights::PATH_UNLINK_FILE, ptr, len, false) {
        Ok(w) => {
            let p = w.path();
            if std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
                return ret(results, err::ISDIR);
            }
            match std::fs::remove_file(&p) {
                Ok(()) => ret(results, err::SUCCESS),
                Err(e) => ret(results, errno_for(&e)),
            }
        }
        Err(e) => ret(results, e),
    }
}

pub fn path_filestat_get(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    path_filestat_get_as(table, c, args, results, false)
}

/// [`path_filestat_get`], in preview 0's layout when `p0` (W18).
pub(crate) fn path_filestat_get_as(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    p0: bool,
) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let flags = arg(args, 1) as u32;
    let (ptr, len, buf) = (arg(args, 2) as u32, arg(args, 3) as u32, arg(args, 4) as u32);
    let follow = flags & LOOKUP_SYMLINK_FOLLOW != 0;
    let w = match resolve(
        table,
        c,
        fd,
        rights::PATH_FILESTAT_GET,
        ptr,
        len,
        follow,
    ) {
        Ok(w) => w,
        Err(e) => return ret(results, e),
    };
    let p = w.path();
    let meta = if follow {
        std::fs::metadata(&p)
    } else {
        std::fs::symlink_metadata(&p)
    };
    match meta {
        Ok(m) => match write_filestat(c, buf, &m, p0) {
            Ok(()) => ret(results, err::SUCCESS),
            Err(e) => ret(results, e),
        },
        Err(e) => ret(results, errno_for(&e)),
    }
}

pub fn path_readlink(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (fd, ptr, len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let (buf, buf_len, out) = (arg(args, 3) as u32, arg(args, 4) as u32, arg(args, 5) as u32);
    let w = match resolve(table, c, fd, rights::PATH_READLINK, ptr, len, false) {
        Ok(w) => w,
        Err(e) => return ret(results, e),
    };
    match std::fs::read_link(w.path()) {
        Ok(t) => {
            let bytes = match os_to_bytes(t.as_os_str()) {
                Ok(b) => b,
                Err(e) => return ret(results, e),
            };
            let n = bytes.len().min(buf_len as usize);
            let Some(dst) = c.write(MEM, u64::from(buf), n) else {
                return ret(results, err::FAULT);
            };
            dst.copy_from_slice(&bytes[..n]);
            if write_u32(c, out, n as u32).is_none() {
                return ret(results, err::FAULT);
            }
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, errno_for(&e)),
    }
}

pub fn path_symlink(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
) -> Result<(), Trap> {
    let (old_ptr, old_len) = (arg(args, 0) as u32, arg(args, 1) as u32);
    let fd = arg(args, 2);
    let (new_ptr, new_len) = (arg(args, 3) as u32, arg(args, 4) as u32);
    let target = match read_path(c, old_ptr, old_len) {
        Ok(t) => t,
        Err(e) => return ret(results, e),
    };
    // Refuse to *plant* an escaping link, even though the walk would contain it at follow
    // time. See `escapes_relative` for why this is a separate obligation.
    if is_absolute_target(&target) || escapes_relative(&target) {
        return ret(results, err::NOTCAPABLE);
    }
    let w = match resolve(table, c, fd, rights::PATH_SYMLINK, new_ptr, new_len, false) {
        Ok(w) => w,
        Err(e) => return ret(results, e),
    };
    let link = w.path();
    let t = match core::str::from_utf8(&target) {
        Ok(t) => PathBuf::from(t),
        Err(_) => return ret(results, err::INVAL),
    };
    match make_symlink(&t, &link, w.dir.join(&t).is_dir()) {
        Ok(()) => ret(results, err::SUCCESS),
        Err(e) => ret(results, e),
    }
}

/// Create a symlink. The one filesystem call with no portable spelling in `std`, so each
/// platform gets its own body — and a host that has neither says **`NOSYS`** rather than
/// reporting a success it did not perform.
///
/// `target_is_dir` is only consulted on Windows, which must be told at creation time which
/// kind of link it is making.
fn make_symlink(target: &Path, link: &Path, target_is_dir: bool) -> Result<(), i32> {
    // platform: win-x64 win-arm64 — symlink_dir / symlink_file, and creation needs privilege
    // (Developer Mode or admin); every other ID — one `symlink` (cmem/platforms.md).
    #[cfg(unix)]
    {
        let _ = target_is_dir;
        std::os::unix::fs::symlink(target, link).map_err(|e| errno_for(&e))
    }
    #[cfg(windows)]
    {
        if target_is_dir {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
        .map_err(|e| errno_for(&e))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (target, link, target_is_dir);
        Err(err::NOSYS)
    }
}

/// `path_rename` and `path_link` — the two calls that walk *two* paths, each against its own
/// directory fd, so a rename can never move a file across a sandbox boundary.
pub fn path_rename_or_link(
    table: &FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    link: bool,
) -> Result<(), Trap> {
    // `path_link` has an extra leading `old_flags`; everything after it lines up.
    let s = usize::from(link);
    let old_fd = arg(args, 0);
    let (old_ptr, old_len) = (arg(args, 1 + s) as u32, arg(args, 2 + s) as u32);
    let new_fd = arg(args, 3 + s);
    let (new_ptr, new_len) = (arg(args, 4 + s) as u32, arg(args, 5 + s) as u32);
    let (need_src, need_dst) = if link {
        (rights::PATH_LINK_SOURCE, rights::PATH_LINK_TARGET)
    } else {
        (rights::PATH_RENAME_SOURCE, rights::PATH_RENAME_TARGET)
    };
    let old = match resolve(table, c, old_fd, need_src, old_ptr, old_len, false) {
        Ok(w) => w,
        Err(e) => return ret(results, e),
    };
    let new = match resolve(table, c, new_fd, need_dst, new_ptr, new_len, false) {
        Ok(w) => w,
        Err(e) => return ret(results, e),
    };
    let r = if link {
        std::fs::hard_link(old.path(), new.path())
    } else {
        std::fs::rename(old.path(), new.path())
    };
    match r {
        Ok(()) => ret(results, err::SUCCESS),
        Err(e) => ret(results, errno_for(&e)),
    }
}

// ---- Symlink-creation policy, enforced at COMPILE TIME -----------------------------------
//
// 🔒 **Owner policy, 2026-08-10: a workload run may not plant symlinks.** Composing modules over
// shared linear memory is the *store's* job — imported memories are genuinely shared — so nothing in
// a normal run needs the filesystem to grow new links. Denying creation removes a guest-controlled
// primitive that a *second* process could later repoint, which matters precisely because the mid-run
// swap (TOCTOU) is the residual this project has accepted rather than closed. Installer-shaped work
// legitimately needs it, so it is opt-in (`--allow-symlink`), not unavailable.
//
// These are `const` assertions rather than `#[test]`s deliberately: every operand is a compile-time
// constant, so a violation should fail the **build**, not wait for someone to run the suite. It also
// means the policy cannot be broken by a crate that depends on this one without noticing.

/// `--dir` must not grant symlink creation.
const _: () = assert!(rights::READ_WRITE & rights::PATH_SYMLINK == 0);

/// ...but it is a **one-bit narrowing** of `ALL`, not a different capability set — otherwise this
/// would quietly take away something real guests depend on.
const _: () = assert!(rights::ALL & !rights::READ_WRITE == rights::PATH_SYMLINK);

/// The installer case stays expressible: `--allow-symlink` grants `ALL`, which includes it.
const _: () = assert!(rights::ALL & rights::PATH_SYMLINK != 0);

/// Read-only was already stricter and must stay so — it denies creation for a **second, independent**
/// reason, namely that `PATH_SYMLINK` is in `WRITE_MASK`.
const _: () = assert!(rights::READ_ONLY & rights::PATH_SYMLINK == 0);
const _: () = assert!(rights::WRITE_MASK & rights::PATH_SYMLINK != 0);

/// ⚠️ The policy governs **creation**, not traversal. Following a pre-existing in-sandbox link needs
/// `PATH_OPEN`, which both grants keep — otherwise "deny symlink creation" would silently become
/// "break every guest that reads through a link the operator placed", a far larger change.
const _: () = assert!(rights::READ_WRITE & rights::PATH_OPEN != 0);
const _: () = assert!(rights::READ_ONLY & rights::PATH_OPEN != 0);

/// A scratch directory that cleans itself up. No `tempfile` dependency — the zero-dep
/// decision applies to dev-dependencies too.
#[cfg(test)]
pub(crate) struct Scratch(pub PathBuf);

#[cfg(test)]
impl Scratch {
    pub fn new(tag: &str) -> Scratch {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(alloc::format!(
            "wasmrt-fs-{tag}-{nanos}-{}",
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).expect("scratch dir");
        Scratch(std::fs::canonicalize(&p).expect("canonical scratch"))
    }
    pub fn join(&self, s: &str) -> PathBuf {
        self.0.join(s)
    }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// I8: the three directory errors map by KIND, so they hold on every host — an error made
    /// from a kind has no raw code, which the raw-code mapping before 2026-11-23 sent to `IO`.
    #[test]
    fn directory_errors_map_by_kind_not_by_raw_code() {
        use std::io::{Error, ErrorKind as K};
        assert_eq!(errno_for(&Error::from(K::NotADirectory)), errno::NOTDIR);
        assert_eq!(errno_for(&Error::from(K::IsADirectory)), errno::ISDIR);
        assert_eq!(errno_for(&Error::from(K::DirectoryNotEmpty)), errno::NOTEMPTY);
        assert_eq!(errno_for(&Error::from(K::Other)), errno::IO);
    }

    /// I8: each platform's OWN codes for the three errors (macOS's ENOTEMPTY is 66, Linux's 39).
    #[test]
    fn each_hosts_own_directory_codes_map() {
        use std::io::Error;
        // platform: win-x64 win-arm64 — ERROR_DIRECTORY 267, ERROR_DIR_NOT_EMPTY 145.
        #[cfg(windows)]
        let (notdir, isdir, notempty) = (Some(267), None, 145);
        // platform: linux-x64 linux-arm64 — ENOTDIR 20, EISDIR 21, ENOTEMPTY 39.
        #[cfg(target_os = "linux")]
        let (notdir, isdir, notempty) = (Some(20), Some(21), 39);
        // platform: mac-x64 mac-arm64 — ENOTDIR 20, EISDIR 21, ENOTEMPTY 66.
        #[cfg(target_os = "macos")]
        let (notdir, isdir, notempty) = (Some(20), Some(21), 66);
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            if let Some(c) = notdir {
                assert_eq!(errno_for(&Error::from_raw_os_error(c)), errno::NOTDIR, "code {c}");
            }
            if let Some(c) = isdir {
                assert_eq!(errno_for(&Error::from_raw_os_error(c)), errno::ISDIR, "code {c}");
            }
            assert_eq!(errno_for(&Error::from_raw_os_error(notempty)), errno::NOTEMPTY, "code {notempty}");
        }
    }

    /// I8 end to end: removing a non-empty directory on this host reports NOTEMPTY, not IO.
    #[test]
    fn removing_a_non_empty_directory_reports_notempty() {
        let dir = std::env::temp_dir().join(alloc::format!("wasmrt_i8_notempty_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("inner")).expect("scratch dir");
        let e = std::fs::remove_dir(&dir).expect_err("a non-empty directory is not removed");
        let got = errno_for(&e);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got, errno::NOTEMPTY, "remove_dir on a non-empty directory gave {e}");
    }

    /// Creating a symlink needs privilege on Windows (admin or Developer Mode). Where it is
    /// unavailable the symlink tests cannot run — and per the project's honesty rule they
    /// say so out loud rather than passing quietly.
    fn symlink(target: &Path, link: &Path, dir: bool) -> bool {
        #[cfg(unix)]
        {
            let _ = dir;
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            let r = if dir {
                std::os::windows::fs::symlink_dir(target, link)
            } else {
                std::os::windows::fs::symlink_file(target, link)
            };
            r.is_ok()
        }
    }

    fn skip(what: &str) {
        std::eprintln!("SKIPPED (symlinks unavailable — needs Developer Mode): {what}");
    }

    // --- the properties that hold with no symlinks involved --------------------

    #[test]
    fn dot_dot_can_never_rise_above_the_preopen() {
        let s = Scratch::new("updot");
        std::fs::create_dir(s.join("sub")).unwrap();
        // Straight up, and the sneakier "descend then climb twice".
        assert_eq!(walk(&s.0, b"..", true).err(), Some(errno::NOTCAPABLE));
        assert_eq!(
            walk(&s.0, b"sub/../..", true).err(),
            Some(errno::NOTCAPABLE)
        );
        assert_eq!(
            walk(&s.0, b"sub/../../../etc/passwd", true).err(),
            Some(errno::NOTCAPABLE)
        );
        // But climbing back to where you started is fine.
        let w = walk(&s.0, b"sub/../sub", true).expect("in-sandbox climb");
        assert_eq!(w.path(), s.join("sub"));
    }

    #[test]
    fn a_walk_never_returns_an_unnormalized_path() {
        let s = Scratch::new("norm");
        std::fs::create_dir(s.join("a")).unwrap();
        std::fs::write(s.join("a/f"), b"x").unwrap();
        let w = walk(&s.0, b"./a/./f", true).unwrap();
        assert!(is_normalized(&w.path()), "{:?}", w.path());
        assert_eq!(w.path(), s.join("a").join("f"));
    }

    #[test]
    fn device_and_nt_namespace_components_are_refused() {
        let s = Scratch::new("dev");
        for p in [
            &b"C:"[..],
            b"C:/Windows",
            b"?/x",
            b"??/x",
            b"a/C:/b",
            b"\\\\?\\C:\\x",
        ] {
            assert_eq!(
                walk(&s.0, p, true).err(),
                Some(errno::NOTCAPABLE),
                "should refuse {:?}",
                String::from_utf8_lossy(p)
            );
        }
    }

    #[test]
    fn an_embedded_nul_is_refused_before_it_can_truncate() {
        let s = Scratch::new("nul");
        assert_eq!(walk(&s.0, b"a\0/../../etc", true).err(), Some(errno::INVAL));
    }

    #[test]
    fn an_absolute_guest_path_names_the_preopen_root_not_the_host_root() {
        let s = Scratch::new("abs");
        std::fs::write(s.join("f"), b"in").unwrap();
        // Leading separators are components that split to empty, so they are skipped and
        // the path resolves relative to the root — it can never reach the host's `/`.
        let w = walk(&s.0, b"/f", true).expect("absolute re-bases to the preopen");
        assert_eq!(w.path(), s.join("f"));
    }

    #[test]
    fn a_missing_final_component_resolves_so_create_can_work() {
        let s = Scratch::new("missing");
        let w = walk(&s.0, b"new.txt", true).expect("missing final is not an error");
        assert_eq!(w.path(), s.join("new.txt"));
        // A missing *intermediate* component is still an error.
        assert_eq!(walk(&s.0, b"nodir/new.txt", true).err(), Some(errno::NOENT));
    }

    #[test]
    fn an_intermediate_non_directory_is_refused() {
        let s = Scratch::new("notdir");
        std::fs::write(s.join("f"), b"x").unwrap();
        assert_eq!(walk(&s.0, b"f/inside", true).err(), Some(errno::NOTDIR));
    }

    // --- the mandated adversarial test: a canary OUTSIDE the preopen -----------

    #[test]
    fn a_symlink_out_of_the_sandbox_can_never_read_the_canary() {
        let outer = Scratch::new("canary-outer");
        let canary = outer.join("canary.txt");
        std::fs::write(&canary, b"SECRET").unwrap();
        let root = outer.join("sandbox");
        std::fs::create_dir(&root).unwrap();
        let root = std::fs::canonicalize(&root).unwrap();

        // Four ways to point out: absolute to the host, relative climb, a two-hop chain,
        // and a symlinked *directory* used as an intermediate component.
        if !symlink(&canary, &root.join("abs"), false) {
            skip("a_symlink_out_of_the_sandbox_can_never_read_the_canary");
            return;
        }
        symlink(Path::new("../canary.txt"), &root.join("rel"), false);
        symlink(Path::new("rel"), &root.join("hop"), false);
        symlink(&outer.0, &root.join("outdir"), true);

        // The property under test is not *which* errno comes back, nor where a re-based
        // path lands — it is that no walk can ever produce a path that reads the canary.
        // Asserting the outcome rather than the mechanism is what makes this test survive
        // a change of mechanism.
        for p in [
            &b"abs"[..],
            b"rel",
            b"hop",
            b"outdir/canary.txt",
            b"../canary.txt",
            b"./sub/../../canary.txt",
        ] {
            let named = String::from_utf8_lossy(p).into_owned();
            if let Ok(w) = walk(&root, p, true) {
                let got = w.path();
                assert!(
                    got.starts_with(&root),
                    "{named} resolved outside the sandbox: {got:?}"
                );
                assert_ne!(
                    std::fs::read(&got).ok().as_deref(),
                    Some(&b"SECRET"[..]),
                    "{named} READ THE CANARY at {got:?}"
                );
            }
        }

        // And the canary is still exactly where it was, unread.
        assert_eq!(std::fs::read(&canary).unwrap(), b"SECRET");
    }

    #[test]
    fn a_symlink_inside_the_sandbox_is_followed_normally() {
        let s = Scratch::new("follow");
        std::fs::create_dir(s.join("d")).unwrap();
        std::fs::write(s.join("d/real.txt"), b"hello").unwrap();
        if !symlink(Path::new("d/real.txt"), &s.join("link"), false) {
            skip("a_symlink_inside_the_sandbox_is_followed_normally");
            return;
        }
        let w = walk(&s.0, b"link", true).expect("in-sandbox link resolves");
        assert_eq!(std::fs::read(w.path()).unwrap(), b"hello");

        // `follow_final = false` leaves it alone — what unlink/readlink need.
        let w = walk(&s.0, b"link", false).expect("unfollowed");
        assert!(w.final_is_symlink);
        assert_eq!(w.path(), s.join("link"));
    }

    /// 🔒🔒 **THE ESCAPE.** A link inside the preopen, pointing outside it, opened with
    /// `dirflags = 0` — the guest explicitly NOT asking to follow symlinks. `walk` leaves the final
    /// component unresolved (which `unlink`/`readlink` need), `verify_beneath` only covers the
    /// CONTAINING directory, and `path_open` then handed the path to the OS, which followed it.
    ///
    /// The fix is `path_open` consulting `final_is_symlink` — a field that existed, was documented,
    /// and was read by nothing but a test.
    #[test]
    fn an_unfollowed_final_symlink_is_refused_rather_than_opened_by_the_os() {
        let s = Scratch::new("nofollow");
        let outside = s.0.parent().unwrap().join("nofollow_outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), b"SECRET").unwrap();
        if !symlink(&outside.join("secret.txt"), &s.join("link"), false) {
            skip("an_unfollowed_final_symlink_is_refused_rather_than_opened_by_the_os");
            return;
        }
        // The walk itself still resolves nothing — that is what unlink and readlink rely on …
        let w = walk(&s.0, b"link", false).expect("the link itself is nameable");
        assert!(w.final_is_symlink, "the guard must be set for path_open to see it");

        // … and the escape is that this path, handed to the OS, reads the file outside. The fix
        // lives in `path_open`; here we pin the FACT that makes it necessary, so the next reader
        // cannot mistake `final_is_symlink` for decoration.
        assert_eq!(
            std::fs::read(w.path()).unwrap(),
            b"SECRET",
            "the OS follows it — which is exactly why path_open must refuse first"
        );
        // With FOLLOW asked for, the walk resolves the link ITSELF and the escape is gone: an
        // ABSOLUTE target is reinterpreted as relative to the preopen root (the documented rule),
        // so it names something inside the sandbox — here, nothing at all.
        assert_eq!(
            walk(&s.0, b"link", true).err(),
            Some(errno::NOENT),
            "an absolute target is re-rooted at the preopen, never followed off it"
        );
    }

    /// ⚠️ `fd_renumber`'s target is a GUEST number and the table is a dense `Vec`:
    /// `fd_renumber(3, 2147483646)` asked for two billion slots and killed the host.
    #[test]
    fn renumbering_to_an_absurd_fd_is_refused_rather_than_allocated() {
        let mut t = FdTable::default();
        let fd = t.insert(FdEntry::Dir(DirFd {
            host: std::path::PathBuf::from("."),
            preopen_name: None,
            rights_base: rights::ALL,
            rights_inheriting: rights::ALL,
        }));
        assert!(!t.renumber(fd, i32::MAX - 1), "past the ceiling is a bad fd, not an allocation");
        assert!(!t.renumber(fd, (MAX_FD + 1) as i32));
        assert!(t.renumber(fd, 9), "an ordinary renumber still works");
        assert!(t.get(9).is_some());
    }

    /// ⚠️ A symlink target that is not valid UTF-8 must be REFUSED, not lossily converted: the
    /// replacement character names a different path, and `walk` would resolve that one.
    #[test]
    fn a_target_that_is_not_utf8_is_refused_rather_than_silently_renamed() {
        assert_eq!(os_to_bytes(std::ffi::OsStr::new("plain/path")), Ok(b"plain/path".to_vec()));
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            // A lone high surrogate: representable in a Windows path, not in UTF-8.
            let bad = std::ffi::OsString::from_wide(&[0xD800, 0x0041]);
            assert_eq!(os_to_bytes(&bad), Err(errno::INVAL));
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let bad = std::ffi::OsStr::from_bytes(b"\xff\xfe");
            assert_eq!(os_to_bytes(bad), Err(errno::INVAL));
        }
    }

    #[test]
    fn a_symlink_cycle_ends_in_eloop_rather_than_hanging() {
        let s = Scratch::new("loop");
        if !symlink(Path::new("b"), &s.join("a"), false) {
            skip("a_symlink_cycle_ends_in_eloop_rather_than_hanging");
            return;
        }
        symlink(Path::new("a"), &s.join("b"), false);
        assert_eq!(walk(&s.0, b"a", true).err(), Some(errno::LOOP));
    }

    // --- the create-time landmine check ---------------------------------------

    #[test]
    fn an_escaping_symlink_target_is_recognised_at_creation() {
        // The walk contains these at follow time; this is the separate obligation to refuse
        // planting one, so the next privileged reader does not trip over it.
        assert!(escapes_relative(b"../x"));
        assert!(escapes_relative(b"a/../../x"));
        assert!(escapes_relative(b".."));
        // In-sandbox round trips are fine.
        assert!(!escapes_relative(b"a/../b"));
        assert!(!escapes_relative(b"./a/b"));
        assert!(!escapes_relative(b"a/b/../.."));
    }

    #[test]
    fn rights_are_a_lattice_read_only_removes_every_mutating_bit() {
        // `const {}` so a future edit to the masks fails to *compile* rather than failing a
        // test run — these are the sandbox's shape, not a behaviour that can drift.
        const {
            assert!(rights::READ_ONLY & rights::WRITE_MASK == 0);
            assert!(rights::READ_ONLY & rights::FD_READ != 0);
            assert!(rights::READ_ONLY & rights::PATH_OPEN != 0);
            assert!(rights::READ_ONLY & rights::PATH_UNLINK_FILE == 0);
            assert!(rights::ALL & rights::FD_WRITE != 0);
        }
    }

    #[test]
    fn the_fd_table_reuses_the_lowest_free_slot() {
        let mut t = FdTable::new();
        assert!(matches!(t.get(1), Some(FdEntry::Stdout)));
        let a = t.insert(FdEntry::Stdin);
        assert_eq!(a, 3);
        let b = t.insert(FdEntry::Stdin);
        assert_eq!(b, 4);
        assert!(t.close(a));
        assert!(!t.close(a), "double close must not succeed");
        assert_eq!(t.insert(FdEntry::Stdin), 3, "lowest free slot is reused");
        assert!(t.renumber(4, 9));
        assert!(t.get(4).is_none());
        assert!(t.get(9).is_some());
        assert!(t.get(-1).is_none(), "a negative fd is not a slot");
    }
}


