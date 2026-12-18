// SPDX-License-Identifier: MIT OR Apache-2.0
//! The **virtual directory** (W19 step 3, phase 1; owner, 2026-12-18): an in-memory tree a guest sees as a
//! preopen, so a guest has files where the host has none to give (a browser), or where the embedder would rather
//! not give its own (a test, a sandbox).
//!
//! # The same rules as a host directory
//!
//! Only the storage differs. Every call keeps the host directory's order of checks (the fd, then the right,
//! then the guest's path read from memory, then the walk) and its errnos, and the walk is the same algorithm
//! as [`fs::walk`]'s: one component at a time, `..` popping a stack that never goes below the directory fd it
//! started from, a NUL byte INVAL, a component naming a device NOTCAPABLE, a name that is not UTF-8 INVAL. A
//! guest cannot leave the tree because there is nothing outside it to name. `fs.rs`'s tests of the walk have a
//! counterpart here, and `a_guest_sees_the_same_answers_from_a_virtual_and_a_host_directory` runs one guest's
//! calls on both kinds of directory and requires the same answers.
//!
//! # What it does not have (phase 1)
//!
//! No symbolic links: `path_symlink` is NOTSUP after its checks, `path_readlink` INVAL (nothing is a link). Hard
//! links to files are kept (`path_link`). `dev` and `ino` read 0, as a host directory's do here.
//!
//! # Memory is bounded
//!
//! Every byte a guest can make the tree hold counts against its limit ([`VirtualDir::with_limit`], default
//! [`DEFAULT_LIMIT`]): file contents, each entry's name, and [`NODE_COST`] per file or directory. A write or a
//! resize past it is NOSPC (a write that fits in part writes that part, as a full disk does), and a host that
//! cannot grow a file's buffer also answers NOSPC rather than aborting.
//!
//! # Shape
//!
//! [`VirtualDir`] is a handle (`Arc<Mutex<..>>`): clone it to give the same tree to many guests (one per runner,
//! the owner's D2) and keep one to put files in and take them out. A guest's fds on it live in a table parallel
//! to the host fds, as W18's sockets do, so [`fs::FdEntry`] and [`fs::DirFd`] are unchanged (the owner's D3:
//! additive). A file or directory an fd holds stays alive after it is unlinked, until the fd closes.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::fs::{self, fdflags, filetype, oflags, rights, FdTable, TimeWant};
use super::{arg, errno as err, read_iovecs, slot_ok, write_u32, write_u64, MEM};
use crate::interp::{Caller, Trap, Value};

/// The bytes a tree may hold unless the embedder chooses: 256 MiB.
pub const DEFAULT_LIMIT: u64 = 256 << 20;

/// What one file or directory costs against the limit, beyond its contents and its name: so a guest that makes
/// millions of empty files still runs into the limit.
pub const NODE_COST: u64 = 128;

/// The root directory's node.
const ROOT: u32 = 0;

enum Kind {
    Dir(BTreeMap<Vec<u8>, u32>),
    File(Vec<u8>),
}

struct Node {
    kind: Kind,
    /// A directory's parent (the root's is itself), so a rename can refuse to move a directory under itself.
    parent: u32,
    /// Directory entries naming it: 0 once unlinked (a directory has at most one).
    links: u32,
    /// Guest fds holding it. A node is freed, and its number reused, only when both are 0.
    opens: u32,
    atim: u64,
    mtim: u64,
    ctim: u64,
}

impl Node {
    fn is_dir(&self) -> bool {
        matches!(self.kind, Kind::Dir(_))
    }
}

/// The tree behind a [`VirtualDir`].
pub(crate) struct Tree {
    nodes: Vec<Option<Node>>,
    free: Vec<u32>,
    used: u64,
    limit: u64,
}

/// Nanoseconds since the epoch, now.
fn now() -> u64 {
    fs::nanos_of(Ok(std::time::SystemTime::now()))
}

/// Where a walk on the tree ended: the directory, and the final name in it (`None`: the directory itself).
pub(crate) struct VWalk {
    dir: u32,
    name: Option<Vec<u8>>,
}

impl Tree {
    fn new(limit: u64) -> Tree {
        let t = now();
        let root = Node { kind: Kind::Dir(BTreeMap::new()), parent: ROOT, links: 1, opens: 0, atim: t, mtim: t, ctim: t };
        Tree { nodes: alloc::vec![Some(root)], free: Vec::new(), used: NODE_COST, limit }
    }

    fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize)?.as_ref()
    }

    fn node_mut(&mut self, id: u32) -> Option<&mut Node> {
        self.nodes.get_mut(id as usize)?.as_mut()
    }

    fn entries(&self, dir: u32) -> Option<&BTreeMap<Vec<u8>, u32>> {
        match &self.node(dir)?.kind {
            Kind::Dir(e) => Some(e),
            Kind::File(_) => None,
        }
    }

    fn lookup(&self, dir: u32, name: &[u8]) -> Option<u32> {
        self.entries(dir)?.get(name).copied()
    }

    /// Count `n` more bytes against the limit, or NOSPC.
    fn charge(&mut self, n: u64) -> Result<(), i32> {
        match self.used.checked_add(n) {
            Some(u) if u <= self.limit => {
                self.used = u;
                Ok(())
            }
            _ => Err(err::NOSPC),
        }
    }

    fn refund(&mut self, n: u64) {
        self.used = self.used.saturating_sub(n);
    }

    /// A new node, linked once, under `parent`; its cost charged.
    fn alloc(&mut self, kind: Kind, parent: u32) -> Result<u32, i32> {
        self.charge(NODE_COST)?;
        let t = now();
        let node = Node { kind, parent, links: 1, opens: 0, atim: t, mtim: t, ctim: t };
        if let Some(id) = self.free.pop() {
            self.nodes[id as usize] = Some(node);
            return Ok(id);
        }
        let Ok(id) = u32::try_from(self.nodes.len()) else {
            self.refund(NODE_COST);
            return Err(err::NOSPC);
        };
        self.nodes.push(Some(node));
        Ok(id)
    }

    /// Free a node once nothing names it and no fd holds it.
    fn maybe_free(&mut self, id: u32) {
        let Some(n) = self.node(id) else { return };
        if n.links > 0 || n.opens > 0 || id == ROOT {
            return;
        }
        let bytes = match &n.kind {
            Kind::File(d) => d.len() as u64,
            Kind::Dir(_) => 0,
        };
        self.nodes[id as usize] = None;
        self.free.push(id);
        self.refund(NODE_COST + bytes);
    }

    /// An fd let go of `id`.
    fn release(&mut self, id: u32) {
        if let Some(n) = self.node_mut(id) {
            n.opens = n.opens.saturating_sub(1);
        }
        self.maybe_free(id);
    }

    /// Add `name -> id` to directory `dir`, charging the name.
    fn link_entry(&mut self, dir: u32, name: Vec<u8>, id: u32) -> Result<(), i32> {
        self.charge(name.len() as u64)?;
        let t = now();
        let Some(Node { kind: Kind::Dir(e), mtim, ctim, .. }) = self.node_mut(dir) else {
            return Err(err::NOTDIR);
        };
        e.insert(name, id);
        (*mtim, *ctim) = (t, t);
        Ok(())
    }

    /// Remove `name` from directory `dir`; the node it named.
    fn unlink_entry(&mut self, dir: u32, name: &[u8]) -> Option<u32> {
        let t = now();
        let Some(Node { kind: Kind::Dir(e), mtim, ctim, .. }) = self.node_mut(dir) else {
            return None;
        };
        let id = e.remove(name)?;
        (*mtim, *ctim) = (t, t);
        self.refund(name.len() as u64);
        Some(id)
    }

    /// Drop one link to `id`: a directory's only one, a file's one of possibly several.
    fn drop_link(&mut self, id: u32) {
        if let Some(n) = self.node_mut(id) {
            n.links = if n.is_dir() { 0 } else { n.links.saturating_sub(1) };
            n.ctim = now();
        }
        self.maybe_free(id);
    }

    /// Unlink `id` and, if it is a directory, everything under it: iteratively, so a deep tree cannot exhaust
    /// the host's stack.
    fn drop_subtree(&mut self, id: u32) {
        let mut todo = alloc::vec![id];
        while let Some(id) = todo.pop() {
            let children = match self.node_mut(id) {
                Some(Node { kind: Kind::Dir(e), .. }) => core::mem::take(e),
                _ => BTreeMap::new(),
            };
            for (name, child) in children {
                self.refund(name.len() as u64);
                todo.push(child);
            }
            self.drop_link(id);
        }
    }

    /// Whether `dir` is `ancestor` or beneath it (directories only; parent links are kept for them).
    fn is_within(&self, mut dir: u32, ancestor: u32) -> bool {
        loop {
            if dir == ancestor {
                return true;
            }
            match self.node(dir) {
                Some(n) if n.links > 0 && dir != ROOT && n.parent != dir => dir = n.parent,
                _ => return false,
            }
        }
    }

    /// Resolve `path` from directory `start`, as [`fs::walk`] resolves one beneath a host directory (the module
    /// doc lists the rules), stopping before the final component.
    fn walk(&self, start: u32, path: &[u8]) -> Result<VWalk, i32> {
        if path.contains(&0) {
            return Err(err::INVAL);
        }
        if path.split(|&c| c == b'/' || c == b'\\').any(fs::component_is_forbidden) {
            return Err(err::NOTCAPABLE);
        }
        let mut stack: Vec<u32> = Vec::new();
        let mut pending: Vec<&[u8]> = path.split(|&c| c == b'/' || c == b'\\').collect();
        pending.reverse();
        while let Some(c) = pending.pop() {
            if c.is_empty() || c == b"." {
                continue;
            }
            if c == b".." {
                if stack.pop().is_none() {
                    return Err(err::NOTCAPABLE);
                }
                continue;
            }
            if core::str::from_utf8(c).is_err() {
                return Err(err::INVAL);
            }
            let is_final = pending.is_empty();
            let dir = stack.last().copied().unwrap_or(start);
            match self.lookup(dir, c) {
                _ if is_final => return Ok(VWalk { dir, name: Some(c.to_vec()) }),
                None => return Err(err::NOENT),
                Some(id) if self.node(id).is_some_and(Node::is_dir) => stack.push(id),
                Some(_) => return Err(err::NOTDIR),
            }
        }
        Ok(VWalk { dir: stack.last().copied().unwrap_or(start), name: None })
    }

    /// What a walk names, if it exists.
    fn target(&self, w: &VWalk) -> Option<u32> {
        match &w.name {
            None => Some(w.dir),
            Some(n) => self.lookup(w.dir, n),
        }
    }

    /// A preview-1 `filestat` of `id`.
    fn filestat(&self, id: u32) -> Option<[u8; fs::FILESTAT_LEN]> {
        let n = self.node(id)?;
        let mut s = [0u8; fs::FILESTAT_LEN];
        let (ft, size) = match &n.kind {
            Kind::Dir(_) => (filetype::DIRECTORY, 0),
            Kind::File(d) => (filetype::REGULAR_FILE, d.len() as u64),
        };
        s[16] = ft;
        s[24..32].copy_from_slice(&u64::from(n.links).to_le_bytes());
        s[32..40].copy_from_slice(&size.to_le_bytes());
        s[40..48].copy_from_slice(&n.atim.to_le_bytes());
        s[48..56].copy_from_slice(&n.mtim.to_le_bytes());
        s[56..64].copy_from_slice(&n.ctim.to_le_bytes());
        Some(s)
    }

    fn set_times(&mut self, id: u32, a: TimeWant, m: TimeWant) -> Result<(), i32> {
        let t = now();
        let n = self.node_mut(id).ok_or(err::NOENT)?;
        match a {
            TimeWant::At(v) => n.atim = v,
            TimeWant::Now => n.atim = t,
            TimeWant::Keep => {}
        }
        match m {
            TimeWant::At(v) => n.mtim = v,
            TimeWant::Now => n.mtim = t,
            TimeWant::Keep => {}
        }
        n.ctim = t;
        Ok(())
    }

    /// Resize file `id` to `len`, charging growth: NOSPC past the limit or when the host cannot grow it.
    fn resize(&mut self, id: u32, len: u64) -> Result<(), i32> {
        let old = match self.node(id).map(|n| &n.kind) {
            Some(Kind::File(d)) => d.len() as u64,
            Some(Kind::Dir(_)) => return Err(err::ISDIR),
            None => return Err(err::BADF),
        };
        if len > old {
            self.charge(len - old)?;
        }
        let Ok(new) = usize::try_from(len) else {
            self.refund(len - old);
            return Err(err::NOSPC);
        };
        let t = now();
        let Some(Node { kind: Kind::File(d), mtim, ctim, .. }) = self.node_mut(id) else {
            return Err(err::BADF);
        };
        if new > d.len() && d.try_reserve(new - d.len()).is_err() {
            self.refund(len - old);
            return Err(err::NOSPC);
        }
        d.resize(new, 0);
        (*mtim, *ctim) = (t, t);
        if len < old {
            self.refund(old - len);
        }
        Ok(())
    }

    /// The file's bytes.
    fn data(&self, id: u32) -> Option<&Vec<u8>> {
        match &self.node(id)?.kind {
            Kind::File(d) => Some(d),
            Kind::Dir(_) => None,
        }
    }

    /// A host-side path, `/`-separated and relative to the root (a leading `/` is allowed): its components, or
    /// INVAL for `..` or a component a guest could not name either.
    fn host_components(path: &str) -> Result<Vec<&[u8]>, i32> {
        let mut out = Vec::new();
        for c in path.as_bytes().split(|&b| b == b'/') {
            match c {
                b"" | b"." => {}
                b".." => return Err(err::INVAL),
                c if fs::component_is_forbidden(c) || c.contains(&b'\\') => return Err(err::INVAL),
                c => out.push(c),
            }
        }
        Ok(out)
    }

    /// The directory a host path's parent components name, creating each that is missing when `create`.
    fn host_parent(&mut self, comps: &[&[u8]], create: bool) -> Result<u32, i32> {
        let mut dir = ROOT;
        for c in comps {
            dir = match self.lookup(dir, c) {
                Some(id) if self.node(id).is_some_and(Node::is_dir) => id,
                Some(_) => return Err(err::NOTDIR),
                None if create => {
                    let id = self.alloc(Kind::Dir(BTreeMap::new()), dir)?;
                    if let Err(e) = self.link_entry(dir, c.to_vec(), id) {
                        self.drop_link(id);
                        return Err(e);
                    }
                    id
                }
                None => return Err(err::NOENT),
            };
        }
        Ok(dir)
    }
}

/// An in-memory directory tree to give guests as a preopen ([`super::WasiCtx::preopen_virtual`]). Cloning it
/// gives another handle to the SAME tree.
#[derive(Clone)]
pub struct VirtualDir(Arc<Mutex<Tree>>);

/// One entry of [`VirtualDir::entries`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualEntry {
    /// The path from the root, `/`-separated, without a leading `/`.
    pub path: String,
    pub is_dir: bool,
    /// A file's length in bytes; 0 for a directory.
    pub size: u64,
}

impl Default for VirtualDir {
    fn default() -> VirtualDir {
        VirtualDir::new()
    }
}

impl core::fmt::Debug for VirtualDir {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let t = self.lock();
        f.debug_struct("VirtualDir").field("used", &t.used).field("limit", &t.limit).finish_non_exhaustive()
    }
}

impl VirtualDir {
    /// An empty tree that may hold [`DEFAULT_LIMIT`] bytes.
    #[must_use]
    pub fn new() -> VirtualDir {
        VirtualDir::with_limit(DEFAULT_LIMIT)
    }

    /// An empty tree that may hold `limit` bytes (contents, names and [`NODE_COST`] per entry).
    #[must_use]
    pub fn with_limit(limit: u64) -> VirtualDir {
        VirtualDir(Arc::new(Mutex::new(Tree::new(limit))))
    }

    /// The tree, locked. A panic while it was held cannot leave it half-changed in a way that matters more than
    /// refusing every later call would, so a poisoned lock is taken as it is.
    pub(crate) fn lock(&self) -> MutexGuard<'_, Tree> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `other` is a handle to this same tree.
    #[must_use]
    pub fn same_tree(&self, other: &VirtualDir) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// The bytes the tree holds now, as counted against its limit.
    #[must_use]
    pub fn used(&self) -> u64 {
        self.lock().used
    }

    /// The most bytes the tree may hold.
    #[must_use]
    pub fn limit(&self) -> u64 {
        self.lock().limit
    }

    /// Write `bytes` as the file at `path` (`/`-separated from the root), creating it and any missing parent
    /// directories, replacing what it held.
    ///
    /// # Errors
    /// INVAL for a path with `..`, a forbidden component or no name; NOTDIR when a parent is a file; ISDIR when
    /// `path` is a directory; NOSPC past the limit.
    pub fn write_file(&self, path: &str, bytes: &[u8]) -> Result<(), i32> {
        let mut t = self.lock();
        let comps = Tree::host_components(path)?;
        let Some((name, parents)) = comps.split_last() else {
            return Err(err::INVAL);
        };
        let dir = t.host_parent(parents, true)?;
        let id = match t.lookup(dir, name) {
            Some(id) if t.node(id).is_some_and(Node::is_dir) => return Err(err::ISDIR),
            Some(id) => id,
            None => {
                let id = t.alloc(Kind::File(Vec::new()), dir)?;
                if let Err(e) = t.link_entry(dir, name.to_vec(), id) {
                    t.drop_link(id);
                    return Err(e);
                }
                id
            }
        };
        t.resize(id, 0)?;
        t.resize(id, bytes.len() as u64)?;
        if let Some(Node { kind: Kind::File(d), .. }) = t.node_mut(id) {
            d.copy_from_slice(bytes);
        }
        Ok(())
    }

    /// The bytes of the file at `path`.
    ///
    /// # Errors
    /// NOENT when there is none; ISDIR for a directory; INVAL for a path a guest could not name either.
    pub fn read_file(&self, path: &str) -> Result<Vec<u8>, i32> {
        let t = self.lock();
        let comps = Tree::host_components(path)?;
        let mut id = ROOT;
        for c in &comps {
            id = t.lookup(id, c).ok_or(err::NOENT)?;
        }
        match t.node(id).map(|n| &n.kind) {
            Some(Kind::File(d)) => Ok(d.clone()),
            Some(Kind::Dir(_)) => Err(err::ISDIR),
            None => Err(err::NOENT),
        }
    }

    /// Make the directory at `path` and any missing parents; one that exists is left as it is.
    ///
    /// # Errors
    /// NOTDIR when a component is a file; INVAL as [`VirtualDir::write_file`]; NOSPC past the limit.
    pub fn create_dir_all(&self, path: &str) -> Result<(), i32> {
        let mut t = self.lock();
        let comps = Tree::host_components(path)?;
        t.host_parent(&comps, true).map(|_| ())
    }

    /// Remove the file at `path`, or the directory and everything beneath it. A guest's fd on something removed
    /// keeps it readable until the fd closes, as on a host.
    ///
    /// # Errors
    /// NOENT when nothing is there; INVAL for the root or a path a guest could not name either.
    pub fn remove(&self, path: &str) -> Result<(), i32> {
        let mut t = self.lock();
        let comps = Tree::host_components(path)?;
        let Some((name, parents)) = comps.split_last() else {
            return Err(err::INVAL);
        };
        let dir = t.host_parent(parents, false)?;
        let id = t.unlink_entry(dir, name).ok_or(err::NOENT)?;
        t.drop_subtree(id);
        Ok(())
    }

    /// Every file and directory beneath the root, depth first: each directory followed by what it holds, the
    /// entries of one directory in byte order of their names (`a`, `a/x`, `b`). Iterative, so depth costs no stack.
    #[must_use]
    pub fn entries(&self) -> Vec<VirtualEntry> {
        let t = self.lock();
        let mut out = Vec::new();
        // Pushed in reverse, so they pop in order.
        let mut todo: Vec<(String, u32)> = Vec::new();
        let push_children = |todo: &mut Vec<(String, u32)>, prefix: &str, dir: u32| {
            if let Some(e) = t.entries(dir) {
                for (name, &id) in e.iter().rev() {
                    let name = String::from_utf8_lossy(name);
                    todo.push((if prefix.is_empty() { name.into_owned() } else { alloc::format!("{prefix}/{name}") }, id));
                }
            }
        };
        push_children(&mut todo, "", ROOT);
        while let Some((path, id)) = todo.pop() {
            let Some(n) = t.node(id) else { continue };
            let size = match &n.kind {
                Kind::File(d) => d.len() as u64,
                Kind::Dir(_) => 0,
            };
            if n.is_dir() {
                push_children(&mut todo, &path, id);
            }
            out.push(VirtualEntry { path, is_dir: n.is_dir(), size });
        }
        out
    }
}

// --- the guest's fds on a tree ------------------------------------------------

pub(crate) enum VKind {
    Dir { preopen_name: Option<String> },
    File { pos: u64, append: bool },
}

/// A guest fd on a virtual tree: a directory or an open file. Holding one keeps its node alive.
pub(crate) struct VFd {
    tree: VirtualDir,
    node: u32,
    pub(crate) rights_base: u64,
    pub(crate) rights_inheriting: u64,
    pub(crate) kind: VKind,
}

impl VFd {
    fn open(tree: &VirtualDir, t: &mut Tree, node: u32, base: u64, inheriting: u64, kind: VKind) -> VFd {
        if let Some(n) = t.node_mut(node) {
            n.opens += 1;
        }
        VFd { tree: tree.clone(), node, rights_base: base, rights_inheriting: inheriting, kind }
    }

    /// A preopen of `tree`'s root.
    pub(crate) fn preopen(tree: &VirtualDir, name: &str, rights: u64) -> VFd {
        let mut t = tree.lock();
        VFd::open(tree, &mut t, ROOT, rights, rights, VKind::Dir { preopen_name: Some(String::from(name)) })
    }

    pub(crate) fn filetype(&self) -> u8 {
        match self.kind {
            VKind::Dir { .. } => filetype::DIRECTORY,
            VKind::File { .. } => filetype::REGULAR_FILE,
        }
    }

    /// The bytes left to read from the cursor, for `poll_oneoff` (0 for a directory).
    pub(crate) fn readable(&self) -> u64 {
        match self.kind {
            VKind::File { pos, .. } => {
                self.tree.lock().data(self.node).map_or(0, |d| (d.len() as u64).saturating_sub(pos))
            }
            VKind::Dir { .. } => 0,
        }
    }

    pub(crate) fn set_append(&mut self, on: bool) {
        if let VKind::File { append, .. } = &mut self.kind {
            *append = on;
        }
    }
}

impl Drop for VFd {
    fn drop(&mut self) {
        self.tree.lock().release(self.node);
    }
}

// --- the calls ----------------------------------------------------------------

/// The call names this module answers when their fd is virtual.
const CALLS: &[&str] = &[
    "fd_prestat_get",
    "fd_prestat_dir_name",
    "fd_fdstat_get",
    "fd_filestat_get",
    "fd_filestat_set_size",
    "fd_filestat_set_times",
    "fd_fdstat_set_rights",
    "fd_seek",
    "fd_tell",
    "fd_read",
    "fd_write",
    "fd_pread",
    "fd_pwrite",
    "fd_readdir",
    "path_open",
    "path_create_directory",
    "path_remove_directory",
    "path_unlink_file",
    "path_filestat_get",
    "path_filestat_set_times",
    "path_readlink",
    "path_symlink",
    "path_rename",
    "path_link",
];

/// Whether call `name` with `args` reaches a virtual fd, and so belongs here.
pub(crate) fn routes(table: &FdTable, name: &str, args: &[Value]) -> bool {
    // Cheapest first: a clock or random call (any name not `fd_*` / `path_*`) costs two prefix checks.
    if !(name.starts_with("fd_") || name.starts_with("path_")) || !table.has_virt() || !CALLS.contains(&name) {
        return false;
    }
    match name {
        "path_symlink" => table.virt(arg(args, 2)).is_some(),
        "path_rename" => table.virt(arg(args, 0)).is_some() || table.virt(arg(args, 3)).is_some(),
        "path_link" => table.virt(arg(args, 0)).is_some() || table.virt(arg(args, 4)).is_some(),
        _ => table.virt(arg(args, 0)).is_some(),
    }
}

/// Answer call `name` on a virtual fd (`routes` said it is one). `p0`: preview 0's `filestat` layout.
pub(crate) fn call(
    table: &mut FdTable,
    name: &str,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    p0: bool,
) -> Result<(), Trap> {
    let r = match name {
        "fd_prestat_get" => prestat_get(table, c, args),
        "fd_prestat_dir_name" => prestat_dir_name(table, c, args),
        "fd_fdstat_get" => fdstat_get(table, c, args),
        "fd_filestat_get" => filestat_get(table, c, args, p0),
        "fd_filestat_set_size" => set_size(table, args),
        "fd_filestat_set_times" => fd_set_times(table, args),
        "fd_fdstat_set_rights" => set_rights(table, args),
        "fd_seek" => seek(table, c, args),
        "fd_tell" => tell(table, c, args),
        "fd_read" => read(table, c, args, None),
        "fd_pread" => read(table, c, args, Some(fs::arg_u64(args, 3))),
        "fd_write" => write(table, c, args, None),
        "fd_pwrite" => write(table, c, args, Some(fs::arg_u64(args, 3))),
        "fd_readdir" => readdir(table, c, args),
        "path_open" => open(table, c, args),
        "path_create_directory" => mkdir(table, c, args),
        "path_remove_directory" => rmdir(table, c, args),
        "path_unlink_file" => unlink(table, c, args),
        "path_filestat_get" => path_filestat_get(table, c, args, p0),
        "path_filestat_set_times" => path_set_times(table, c, args),
        "path_readlink" => readlink(table, c, args),
        "path_symlink" => symlink(table, c, args),
        "path_rename" => rename_or_link(table, c, args, false),
        "path_link" => rename_or_link(table, c, args, true),
        _ => Err(err::NOSYS),
    };
    fs::ret(results, r.err().unwrap_or(err::SUCCESS))
}

/// The directory fd `fd` with right `need`, the guest's path read, and the walk from it: the same funnel as the
/// host directory's `resolve`, in its order.
fn resolve(table: &FdTable, c: &Caller<'_>, fd: i32, need: u64, ptr: u32, len: u32) -> Result<(VirtualDir, VWalk), i32> {
    let v = table.virt(fd).ok_or(err::BADF)?;
    let VKind::Dir { .. } = v.kind else {
        return Err(err::NOTDIR);
    };
    if need != 0 && v.rights_base & need != need {
        return Err(err::NOTCAPABLE);
    }
    let path = fs::read_path(c, ptr, len)?;
    let w = v.tree.lock().walk(v.node, &path)?;
    Ok((v.tree.clone(), w))
}

fn prestat_get(table: &FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, buf) = (arg(args, 0), arg(args, 1) as u32);
    let Some(VFd { kind: VKind::Dir { preopen_name: Some(name) }, .. }) = table.virt(fd) else {
        return Err(err::BADF);
    };
    let dst = c.write(MEM, u64::from(buf), 8).ok_or(err::FAULT)?;
    dst.fill(0);
    dst[4..8].copy_from_slice(&u32::try_from(name.len()).unwrap_or(u32::MAX).to_le_bytes());
    Ok(())
}

fn prestat_dir_name(table: &FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, ptr, len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let Some(VFd { kind: VKind::Dir { preopen_name: Some(name) }, .. }) = table.virt(fd) else {
        return Err(err::BADF);
    };
    if (len as usize) < name.len() {
        return Err(err::INVAL);
    }
    c.write(MEM, u64::from(ptr), name.len()).ok_or(err::FAULT)?.copy_from_slice(name.as_bytes());
    Ok(())
}

fn fdstat_get(table: &FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, buf) = (arg(args, 0), arg(args, 1) as u32);
    let v = table.virt(fd).ok_or(err::BADF)?;
    let flags = match v.kind {
        VKind::File { append: true, .. } => fdflags::APPEND,
        _ => 0,
    };
    let dst = c.write(MEM, u64::from(buf), fs::FDSTAT_LEN).ok_or(err::FAULT)?;
    dst.fill(0);
    dst[0] = v.filetype();
    dst[2..4].copy_from_slice(&flags.to_le_bytes());
    dst[8..16].copy_from_slice(&v.rights_base.to_le_bytes());
    dst[16..24].copy_from_slice(&v.rights_inheriting.to_le_bytes());
    Ok(())
}

fn filestat_get(table: &FdTable, c: &mut Caller<'_>, args: &[Value], p0: bool) -> Result<(), i32> {
    let (fd, buf) = (arg(args, 0), arg(args, 1) as u32);
    let v = table.virt(fd).ok_or(err::BADF)?;
    if v.rights_base & rights::FD_FILESTAT_GET == 0 {
        return Err(err::NOTCAPABLE);
    }
    let s = v.tree.lock().filestat(v.node).ok_or(err::BADF)?;
    fs::put_filestat(c, buf, &s, p0)
}

/// The open FILE at `fd` with right `need`: BADF for none or a directory, NOTCAPABLE without the right.
fn file_mut(table: &mut FdTable, fd: i32, need: u64) -> Result<&mut VFd, i32> {
    let v = table.virt_mut(fd).ok_or(err::BADF)?;
    if !matches!(v.kind, VKind::File { .. }) {
        return Err(err::BADF);
    }
    if v.rights_base & need == 0 {
        return Err(err::NOTCAPABLE);
    }
    Ok(v)
}

fn set_size(table: &mut FdTable, args: &[Value]) -> Result<(), i32> {
    let (fd, size) = (arg(args, 0), fs::arg_u64(args, 1));
    let v = file_mut(table, fd, rights::FD_FILESTAT_SET_SIZE)?;
    v.tree.lock().resize(v.node, size)
}

fn fd_set_times(table: &FdTable, args: &[Value]) -> Result<(), i32> {
    let fd = arg(args, 0);
    let v = table.virt(fd).ok_or(err::BADF)?;
    if v.rights_base & rights::FD_FILESTAT_SET_TIMES == 0 {
        return Err(err::NOTCAPABLE);
    }
    let (a, m) = fs::wanted_times(fs::arg_u64(args, 1), fs::arg_u64(args, 2), arg(args, 3) as u16)?;
    v.tree.lock().set_times(v.node, a, m)
}

fn set_rights(table: &mut FdTable, args: &[Value]) -> Result<(), i32> {
    let fd = arg(args, 0);
    let (base, inh) = (fs::arg_u64(args, 1), fs::arg_u64(args, 2));
    let v = table.virt_mut(fd).ok_or(err::BADF)?;
    if base & !v.rights_base != 0 || inh & !v.rights_inheriting != 0 {
        return Err(err::NOTCAPABLE);
    }
    (v.rights_base, v.rights_inheriting) = (base, inh);
    Ok(())
}

fn seek(table: &mut FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let fd = arg(args, 0);
    let offset = args.get(1).map_or(0, |&v| crate::interp::as_i64(v));
    let (whence, out) = (arg(args, 2) as u8, arg(args, 3) as u32);
    if !slot_ok(c, out, 8) {
        return Err(err::FAULT);
    }
    let v = table.virt_mut(fd).ok_or(err::SPIPE)?;
    let VKind::File { pos, .. } = v.kind else {
        return Err(err::SPIPE);
    };
    if v.rights_base & rights::FD_SEEK == 0 {
        return Err(err::NOTCAPABLE);
    }
    let base = match whence {
        0 => 0,
        1 => pos,
        2 => v.tree.lock().data(v.node).map_or(0, |d| d.len() as u64),
        _ => return Err(err::INVAL),
    };
    let new = i128::from(base) + i128::from(offset);
    let new = u64::try_from(new).map_err(|_| err::INVAL)?;
    if let VKind::File { pos, .. } = &mut v.kind {
        *pos = new;
    }
    write_u64(c, out, new).ok_or(err::FAULT)
}

fn tell(table: &mut FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, out) = (arg(args, 0), arg(args, 1) as u32);
    let v = table.virt(fd).ok_or(err::SPIPE)?;
    let VKind::File { pos, .. } = v.kind else {
        return Err(err::SPIPE);
    };
    if v.rights_base & rights::FD_TELL == 0 {
        return Err(err::NOTCAPABLE);
    }
    write_u64(c, out, pos).ok_or(err::FAULT)
}

/// `fd_read` / `fd_pread` (`at`): every buffer and the count's slot checked before anything moves, as on a host
/// file; then the bytes copied straight from the file into guest memory.
fn read(table: &mut FdTable, c: &mut Caller<'_>, args: &[Value], at: Option<u64>) -> Result<(), i32> {
    let (fd, iovs, n) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let out = arg(args, if at.is_some() { 4 } else { 3 }) as u32;
    let vecs = read_iovecs(c, iovs, n).ok_or(err::FAULT)?;
    let v = file_mut(table, fd, rights::FD_READ)?;
    if !slot_ok(c, out, 4) || vecs.iter().any(|&(p, l)| c.write(MEM, u64::from(p), l as usize).is_none()) {
        return Err(err::FAULT);
    }
    let VKind::File { pos, .. } = v.kind else { return Err(err::BADF) };
    let start = at.unwrap_or(pos);
    let mut total = 0usize;
    {
        let t = v.tree.lock();
        let data: &[u8] = t.data(v.node).map_or(&[], Vec::as_slice);
        let mut from = usize::try_from(start).unwrap_or(usize::MAX).min(data.len());
        let mut asked = 0usize;
        for (ptr, len) in vecs {
            let len = (len as usize).min(u32::MAX as usize - asked);
            asked += len;
            if len == 0 {
                continue;
            }
            let k = len.min(data.len() - from);
            if k == 0 {
                break;
            }
            if let Some(dst) = c.write(MEM, u64::from(ptr), k) {
                dst.copy_from_slice(&data[from..from + k]);
            }
            from += k;
            total += k;
            if k < len {
                break;
            }
        }
    }
    if at.is_none()
        && let VKind::File { pos, .. } = &mut v.kind
    {
        *pos = start + total as u64;
    }
    write_u32(c, out, total as u32).ok_or(err::FAULT)
}

/// `fd_write` / `fd_pwrite` (`at`), checked as on a host file; past the limit the part that fits is written, and
/// NOSPC only when nothing does.
fn write(table: &mut FdTable, c: &mut Caller<'_>, args: &[Value], at: Option<u64>) -> Result<(), i32> {
    let (fd, iovs, n) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let out = arg(args, if at.is_some() { 4 } else { 3 }) as u32;
    let vecs = read_iovecs(c, iovs, n).ok_or(err::FAULT)?;
    if !slot_ok(c, out, 4) || vecs.iter().any(|&(p, l)| c.read(MEM, u64::from(p), l as usize).is_none()) {
        return Err(err::FAULT);
    }
    let v = file_mut(table, fd, rights::FD_WRITE)?;
    let VKind::File { pos, append } = v.kind else { return Err(err::BADF) };
    let mut total = 0usize;
    let start;
    {
        let mut t = v.tree.lock();
        let len = t.data(v.node).map_or(0, |d| d.len() as u64);
        start = match at {
            Some(off) => off,
            None if append => len,
            None => pos,
        };
        let mut asked = 0usize;
        let vecs: Vec<(u32, usize)> = vecs
            .into_iter()
            .map(|(p, l)| {
                let l = (l as usize).min(u32::MAX as usize - asked);
                asked += l;
                (p, l)
            })
            .collect();
        if asked > 0 {
            // What fits: the file may grow by what the limit has left.
            let room = t.limit.saturating_sub(t.used);
            let max_end = len.saturating_add(room);
            let fits = max_end.saturating_sub(start).min(asked as u64) as usize;
            if fits == 0 {
                return Err(err::NOSPC);
            }
            let end = start + fits as u64;
            if end > len {
                t.resize(v.node, end)?;
            }
            let t_now = now();
            let Some(Node { kind: Kind::File(d), mtim, ctim, .. }) = t.node_mut(v.node) else {
                return Err(err::BADF);
            };
            let mut at_byte = start as usize;
            for (ptr, len) in vecs {
                let k = len.min(fits - total);
                if k == 0 {
                    continue;
                }
                if let Some(src) = c.read(MEM, u64::from(ptr), k) {
                    d[at_byte..at_byte + k].copy_from_slice(src);
                }
                at_byte += k;
                total += k;
                if total == fits {
                    break;
                }
            }
            (*mtim, *ctim) = (t_now, t_now);
        }
    }
    if at.is_none()
        && let VKind::File { pos, .. } = &mut v.kind
    {
        *pos = start + total as u64;
    }
    write_u32(c, out, total as u32).ok_or(err::FAULT)
}

fn readdir(table: &FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, buf, buf_len) = (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32);
    let cookie = fs::arg_u64(args, 3);
    let out = arg(args, 4) as u32;
    let v = table.virt(fd).ok_or(err::BADF)?;
    if !matches!(v.kind, VKind::Dir { .. }) {
        return Err(err::BADF);
    }
    if v.rights_base & rights::FD_READDIR == 0 {
        return Err(err::NOTCAPABLE);
    }
    let mut blob: Vec<u8> = Vec::new();
    {
        let t = v.tree.lock();
        let mut entries: Vec<(&[u8], u8)> =
            alloc::vec![(&b"."[..], filetype::DIRECTORY), (&b".."[..], filetype::DIRECTORY)];
        if let Some(e) = t.entries(v.node) {
            for (name, &id) in e {
                let ft = if t.node(id).is_some_and(Node::is_dir) { filetype::DIRECTORY } else { filetype::REGULAR_FILE };
                entries.push((name, ft));
            }
        }
        for (i, (name, ft)) in entries.iter().enumerate().skip(usize::try_from(cookie).unwrap_or(usize::MAX)) {
            if blob.len() >= buf_len as usize {
                break;
            }
            let mut hdr = [0u8; fs::DIRENT_LEN];
            hdr[0..8].copy_from_slice(&((i as u64) + 1).to_le_bytes());
            hdr[16..20].copy_from_slice(&(name.len() as u32).to_le_bytes());
            hdr[20] = *ft;
            blob.extend_from_slice(&hdr);
            blob.extend_from_slice(name);
        }
    }
    blob.truncate(buf_len as usize);
    c.write(MEM, u64::from(buf), blob.len()).ok_or(err::FAULT)?.copy_from_slice(&blob);
    write_u32(c, out, blob.len() as u32).ok_or(err::FAULT)
}

fn open(table: &mut FdTable, c: &mut Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let dirfd = arg(args, 0);
    let (ptr, len) = (arg(args, 2) as u32, arg(args, 3) as u32);
    let oflag = arg(args, 4) as u16;
    let (want_base, want_inh) = (fs::arg_u64(args, 5), fs::arg_u64(args, 6));
    let fdflag = arg(args, 7) as u16;
    let out = arg(args, 8) as u32;
    if !slot_ok(c, out, 4) {
        return Err(err::FAULT);
    }
    let (tree, w) = resolve(table, c, dirfd, rights::PATH_OPEN, ptr, len)?;
    let d_inh = table.virt(dirfd).map_or(0, |d| d.rights_inheriting);
    let (base, inheriting) = (want_base & d_inh, want_inh & d_inh);
    let (creat, excl, trunc, want_dir) = (
        oflag & oflags::CREAT != 0,
        oflag & oflags::EXCL != 0,
        oflag & oflags::TRUNC != 0,
        oflag & oflags::DIRECTORY != 0,
    );
    if (creat || trunc) && d_inh & rights::PATH_CREATE_FILE == 0 {
        return Err(err::NOTCAPABLE);
    }
    let vfd = {
        let mut t = tree.lock();
        let existing = t.target(&w);
        let is_dir = existing.and_then(|id| t.node(id)).is_some_and(Node::is_dir);
        if want_dir || is_dir {
            match existing {
                Some(id) if is_dir => {
                    VFd::open(&tree, &mut t, id, base, inheriting, VKind::Dir { preopen_name: None })
                }
                Some(_) => return Err(err::NOTDIR),
                None => return Err(err::NOENT),
            }
        } else {
            if excl && existing.is_some() {
                return Err(err::EXIST);
            }
            let writable = base & (rights::FD_WRITE | rights::FD_ALLOCATE) != 0;
            if trunc && !writable {
                return Err(err::INVAL);
            }
            let id = match existing {
                Some(id) => {
                    if trunc {
                        t.resize(id, 0)?;
                    }
                    id
                }
                None if creat => {
                    let (Some(name), true) = (w.name.clone(), t.node(w.dir).is_some_and(|n| n.links > 0)) else {
                        return Err(err::NOENT);
                    };
                    let id = t.alloc(Kind::File(Vec::new()), w.dir)?;
                    if let Err(e) = t.link_entry(w.dir, name, id) {
                        t.drop_link(id);
                        return Err(e);
                    }
                    id
                }
                None => return Err(err::NOENT),
            };
            let append = fdflag & fdflags::APPEND != 0;
            VFd::open(&tree, &mut t, id, base, inheriting, VKind::File { pos: 0, append })
        }
    };
    let fd = table.insert_virt(vfd);
    write_u32(c, out, fd as u32).ok_or(err::FAULT)
}

/// The path args every one-path `path_*` call shares: fd, pointer, length.
fn path_args(args: &[Value]) -> (i32, u32, u32) {
    (arg(args, 0), arg(args, 1) as u32, arg(args, 2) as u32)
}

fn mkdir(table: &FdTable, c: &Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, ptr, len) = path_args(args);
    let (tree, w) = resolve(table, c, fd, rights::PATH_CREATE_DIRECTORY, ptr, len)?;
    let mut t = tree.lock();
    let Some(name) = w.name else { return Err(err::EXIST) };
    if t.lookup(w.dir, &name).is_some() {
        return Err(err::EXIST);
    }
    if !t.node(w.dir).is_some_and(|n| n.links > 0) {
        return Err(err::NOENT);
    }
    let id = t.alloc(Kind::Dir(BTreeMap::new()), w.dir)?;
    if let Err(e) = t.link_entry(w.dir, name, id) {
        t.drop_link(id);
        return Err(e);
    }
    Ok(())
}

fn rmdir(table: &FdTable, c: &Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, ptr, len) = path_args(args);
    let (tree, w) = resolve(table, c, fd, rights::PATH_REMOVE_DIRECTORY, ptr, len)?;
    let mut t = tree.lock();
    let Some(name) = w.name else { return Err(err::INVAL) };
    let id = t.lookup(w.dir, &name).ok_or(err::NOENT)?;
    match t.entries(id) {
        None => return Err(err::NOTDIR),
        Some(e) if !e.is_empty() => return Err(err::NOTEMPTY),
        Some(_) => {}
    }
    t.unlink_entry(w.dir, &name);
    t.drop_link(id);
    Ok(())
}

fn unlink(table: &FdTable, c: &Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, ptr, len) = path_args(args);
    let (tree, w) = resolve(table, c, fd, rights::PATH_UNLINK_FILE, ptr, len)?;
    let mut t = tree.lock();
    let Some(name) = w.name else { return Err(err::ISDIR) };
    let id = t.lookup(w.dir, &name).ok_or(err::NOENT)?;
    if t.node(id).is_some_and(Node::is_dir) {
        return Err(err::ISDIR);
    }
    t.unlink_entry(w.dir, &name);
    t.drop_link(id);
    Ok(())
}

fn path_filestat_get(table: &FdTable, c: &mut Caller<'_>, args: &[Value], p0: bool) -> Result<(), i32> {
    let fd = arg(args, 0);
    let (ptr, len, buf) = (arg(args, 2) as u32, arg(args, 3) as u32, arg(args, 4) as u32);
    let (tree, w) = resolve(table, c, fd, rights::PATH_FILESTAT_GET, ptr, len)?;
    let s = {
        let t = tree.lock();
        let id = t.target(&w).ok_or(err::NOENT)?;
        t.filestat(id).ok_or(err::NOENT)?
    };
    fs::put_filestat(c, buf, &s, p0)
}

fn path_set_times(table: &FdTable, c: &Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let fd = arg(args, 0);
    let (ptr, len) = (arg(args, 2) as u32, arg(args, 3) as u32);
    let (tree, w) = resolve(table, c, fd, rights::PATH_FILESTAT_SET_TIMES, ptr, len)?;
    let (a, m) = fs::wanted_times(fs::arg_u64(args, 4), fs::arg_u64(args, 5), arg(args, 6) as u16)?;
    let mut t = tree.lock();
    let id = t.target(&w).ok_or(err::NOENT)?;
    t.set_times(id, a, m)
}

fn readlink(table: &FdTable, c: &Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (fd, ptr, len) = path_args(args);
    let (tree, w) = resolve(table, c, fd, rights::PATH_READLINK, ptr, len)?;
    // Nothing in the tree is a link: what exists is not one (INVAL, as POSIX `readlink` on a file).
    if tree.lock().target(&w).is_some() { Err(err::INVAL) } else { Err(err::NOENT) }
}

fn symlink(table: &FdTable, c: &Caller<'_>, args: &[Value]) -> Result<(), i32> {
    let (old_ptr, old_len) = (arg(args, 0) as u32, arg(args, 1) as u32);
    let fd = arg(args, 2);
    let (new_ptr, new_len) = (arg(args, 3) as u32, arg(args, 4) as u32);
    let target = fs::read_path(c, old_ptr, old_len)?;
    if fs::is_absolute_target(&target) || fs::escapes_relative(&target) {
        return Err(err::NOTCAPABLE);
    }
    resolve(table, c, fd, rights::PATH_SYMLINK, new_ptr, new_len)?;
    Err(err::NOTSUP)
}

/// `path_rename` and `path_link` between two directory fds on the SAME tree; anything else is XDEV, as between
/// two filesystems.
fn rename_or_link(table: &FdTable, c: &Caller<'_>, args: &[Value], link: bool) -> Result<(), i32> {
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
    // One side a host directory: its fd must still be a directory, or that is the answer; otherwise XDEV.
    for (fd, other) in [(old_fd, new_fd), (new_fd, old_fd)] {
        if table.virt(fd).is_some() && table.virt(other).is_none() {
            return Err(match table.get(other) {
                None => err::BADF,
                Some(fs::FdEntry::Dir(_)) => err::XDEV,
                Some(_) => err::NOTDIR,
            });
        }
    }
    let (tree, old) = resolve(table, c, old_fd, need_src, old_ptr, old_len)?;
    let (tree2, new) = resolve(table, c, new_fd, need_dst, new_ptr, new_len)?;
    if !tree.same_tree(&tree2) {
        return Err(err::XDEV);
    }
    let mut t = tree.lock();
    let (Some(old_name), Some(new_name)) = (old.name.clone(), new.name.clone()) else {
        return Err(if link { err::EXIST } else { err::INVAL });
    };
    let src = t.lookup(old.dir, &old_name).ok_or(err::NOENT)?;
    if !t.node(new.dir).is_some_and(|n| n.links > 0) {
        return Err(err::NOENT);
    }
    let src_dir = t.node(src).is_some_and(Node::is_dir);
    let dst = t.lookup(new.dir, &new_name);
    if link {
        if src_dir {
            return Err(err::PERM);
        }
        if dst.is_some() {
            return Err(err::EXIST);
        }
        t.link_entry(new.dir, new_name, src)?;
        if let Some(n) = t.node_mut(src) {
            n.links += 1;
            n.ctim = now();
        }
        return Ok(());
    }
    if let Some(dst) = dst {
        if dst == src {
            return Ok(());
        }
        match (src_dir, t.entries(dst)) {
            (true, None) => return Err(err::NOTDIR),
            (true, Some(e)) if !e.is_empty() => return Err(err::NOTEMPTY),
            (false, Some(_)) => return Err(err::ISDIR),
            _ => {}
        }
    }
    if src_dir && t.is_within(new.dir, src) {
        return Err(err::INVAL);
    }
    // Charge the new name before anything moves, so a refusal leaves the tree as it was.
    t.charge(new_name.len() as u64)?;
    t.refund(new_name.len() as u64);
    if let Some(dst) = dst {
        t.unlink_entry(new.dir, &new_name);
        t.drop_link(dst);
    }
    t.unlink_entry(old.dir, &old_name);
    t.link_entry(new.dir, new_name, src)?;
    if let Some(n) = t.node_mut(src) {
        if src_dir {
            n.parent = new.dir;
        }
        n.ctim = now();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::Instance;
    use crate::wasi::{errno as e, fs::Scratch, shared, SharedCtx, WasiCtx};

    const ALL: u64 = rights::ALL;
    // Guest memory: fd result slot, iovec, count, offset, stat buffer, read buffer, dirent buffer, strings.
    const OUT: u32 = 64;
    const IOV: u32 = 80;
    const NW: u32 = 96;
    const OFF: u32 = 104;
    const STAT: u32 = 128;
    const BUF: u32 = 256;
    const DIRENTS: u32 = 512;

    /// A WAT guest built call by call: each `check` records one value (usually an errno) and the value it must
    /// be, so a run reports the first call that answered differently by its label.
    struct Guest {
        data: Vec<(u32, Vec<u8>)>,
        next: u32,
        body: String,
        expect: Vec<(String, i32)>,
    }

    impl Guest {
        fn new() -> Guest {
            Guest { data: Vec::new(), next: 2048, body: String::new(), expect: Vec::new() }
        }

        /// A string in guest memory: `(i32.const ptr) (i32.const len)`.
        fn s(&mut self, t: &[u8]) -> String {
            let off = self.next;
            self.data.push((off, t.to_vec()));
            self.next += t.len() as u32 + 1;
            alloc::format!("(i32.const {off}) (i32.const {})", t.len())
        }

        /// Point the iovec at `bytes` (written) or at the read buffer, `len` long.
        fn iov(&mut self, bytes: &[u8]) {
            let s = self.s(bytes);
            let mut it = s.split(") (");
            let (p, l) = (it.next().unwrap_or_default().trim_start_matches('('), it.next().unwrap_or_default().trim_end_matches(')'));
            self.raw(&alloc::format!("(i32.store (i32.const {IOV}) ({p})) (i32.store (i32.const {}) ({l}))", IOV + 4));
        }

        fn iov_read(&mut self, len: u32) {
            self.raw(&alloc::format!("(i32.store (i32.const {IOV}) (i32.const {BUF})) (i32.store (i32.const {}) (i32.const {len}))", IOV + 4));
        }

        fn raw(&mut self, s: &str) {
            self.body.push_str(s);
            self.body.push('\n');
        }

        fn check(&mut self, label: &str, expr: &str, want: i32) {
            self.raw(&alloc::format!("(call $r {expr})"));
            self.expect.push((String::from(label), want));
        }

        /// `path_open` from `dirfd`, the new fd kept in global `$f`.
        #[allow(clippy::too_many_arguments)] // path_open's own arguments, each test reads better with them named
        fn open(&mut self, label: &str, dirfd: &str, path: &[u8], oflags: u16, base: u64, fdflags: u16, want: i32) {
            let p = self.s(path);
            let call = alloc::format!(
                "(call $path_open {dirfd} (i32.const 0) {p} (i32.const {oflags}) (i64.const {base}) (i64.const {ALL}) (i32.const {fdflags}) (i32.const {OUT}))"
            );
            self.check(label, &call, want);
            self.raw(&alloc::format!("(global.set $f (i32.load (i32.const {OUT})))"));
        }

        fn wat(&self) -> String {
            let mut data = String::new();
            for (off, bytes) in &self.data {
                let esc: String = bytes.iter().map(|b| alloc::format!("\\{b:02x}")).collect();
                data.push_str(&alloc::format!("(data (i32.const {off}) \"{esc}\")\n"));
            }
            alloc::format!(
                r#"(module
  (import "wasi_snapshot_preview1" "path_open" (func $path_open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_create_directory" (func $mkdir (param i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_remove_directory" (func $rmdir (param i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_unlink_file" (func $unlink (param i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_filestat_get" (func $pstat (param i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_rename" (func $rename (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_link" (func $link (param i32 i32 i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_readlink" (func $readlink (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "path_symlink" (func $symlink (param i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_pread" (func $pread (param i32 i32 i32 i64 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_pwrite" (func $pwrite (param i32 i32 i32 i64 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_seek" (func $seek (param i32 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_tell" (func $tell (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_close" (func $close (param i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_renumber" (func $renumber (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_filestat_get" (func $fstat (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_filestat_set_size" (func $setsize (param i32 i64) (result i32)))
  (import "wasi_snapshot_preview1" "fd_readdir" (func $readdir (param i32 i32 i32 i64 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_prestat_get" (func $prestat (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_prestat_dir_name" (func $prestat_name (param i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_fdstat_get" (func $fdstat (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_fdstat_set_rights" (func $setrights (param i32 i64 i64) (result i32)))
  (import "wasi_snapshot_preview1" "fd_fdstat_set_flags" (func $setflags (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "poll_oneoff" (func $poll (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  {data}
  (global $k (mut i32) (i32.const 0))
  (global $f (mut i32) (i32.const 0))
  (global $g (mut i32) (i32.const 0))
  (func $r (param i32)
    (i32.store (i32.add (i32.const 32768) (i32.shl (global.get $k) (i32.const 2))) (local.get 0))
    (global.set $k (i32.add (global.get $k) (i32.const 1))))
  (func (export "run")
    {body})
  (func (export "count") (result i32) (global.get $k))
  (func (export "res") (param i32) (result i32)
    (i32.load (i32.add (i32.const 32768) (i32.shl (local.get 0) (i32.const 2))))))"#,
                body = self.body
            )
        }

        /// Run the guest on `ctx`; every recorded value, in order.
        fn run(&self, ctx: WasiCtx) -> (SharedCtx, Vec<i32>) {
            let bytes = crate::wat::assemble(self.wat().as_bytes()).expect("assemble");
            let md = crate::module::decode(&bytes).expect("decode");
            crate::validate::validate(&md).expect("validate");
            let sh = shared(ctx);
            let imports = crate::wasi::link(&md, &sh).expect("link");
            let mut inst = Instance::new_with_imports(md, imports).expect("instantiate");
            inst.invoke("run", &[]).expect("run trapped");
            let n = crate::interp::as_i32(inst.invoke("count", &[]).expect("count")[0]);
            let got = (0..n)
                .map(|i| crate::interp::as_i32(inst.invoke("res", &[crate::interp::i32_value(i)]).expect("res")[0]))
                .collect();
            (sh, got)
        }

        /// Run on `ctx` and require every recorded value; `what` names the run in a failure.
        fn require(&self, ctx: WasiCtx, what: &str) -> SharedCtx {
            let (sh, got) = self.run(ctx);
            assert_eq!(got.len(), self.expect.len(), "{what}: recorded count");
            for (i, ((label, want), got)) in self.expect.iter().zip(&got).enumerate() {
                assert_eq!(got, want, "{what}: #{i} `{label}`");
            }
            sh
        }
    }

    const F: &str = "(global.get $f)";
    const G: &str = "(global.get $g)";

    /// The guest of `a_guest_sees_the_same_answers_from_a_virtual_and_a_host_directory`: what a program does with
    /// a directory, and the refusals it must get, each answered as a host directory answers it.
    fn shared_script() -> Guest {
        let mut g = Guest::new();
        let ld = |a: u32| alloc::format!("(i32.load (i32.const {a}))");
        let ld8 = |a: u32| alloc::format!("(i32.load8_u (i32.const {a}))");
        let ld64 = |a: u32| alloc::format!("(i32.wrap_i64 (i64.load (i32.const {a})))");

        let d = g.s(b"d");
        g.check("mkdir d", &alloc::format!("(call $mkdir (i32.const 3) {d})"), 0);
        let d = g.s(b"d");
        g.check("mkdir d again", &alloc::format!("(call $mkdir (i32.const 3) {d})"), e::EXIST);
        g.open("create d/f.txt", "(i32.const 3)", b"d/f.txt", oflags::CREAT, ALL, 0, 0);
        g.check("its fd", F, 4);
        g.iov(b"hello world");
        g.check("write", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("written", &ld(NW), 11);
        g.check("seek 0", &alloc::format!("(call $seek {F} (i64.const 0) (i32.const 0) (i32.const {OFF}))"), 0);
        g.check("at", &ld64(OFF), 0);
        g.iov_read(5);
        g.check("read 5", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("read count", &ld(NW), 5);
        g.check("read[0]", &ld8(BUF), i32::from(b'h'));
        g.check("read[4]", &ld8(BUF + 4), i32::from(b'o'));
        g.check("tell", &alloc::format!("(call $tell {F} (i32.const {OFF}))"), 0);
        g.check("told", &ld64(OFF), 5);
        g.iov_read(5);
        g.check("pread at 6", &alloc::format!("(call $pread {F} (i32.const {IOV}) (i32.const 1) (i64.const 6) (i32.const {NW}))"), 0);
        g.check("pread count", &ld(NW), 5);
        g.check("pread[0]", &ld8(BUF), i32::from(b'w'));
        g.iov(b"J");
        g.check("pwrite at 0", &alloc::format!("(call $pwrite {F} (i32.const {IOV}) (i32.const 1) (i64.const 0) (i32.const {NW}))"), 0);
        g.check("tell after p-calls", &alloc::format!("(call $tell {F} (i32.const {OFF}))"), 0);
        g.check("cursor unmoved", &ld64(OFF), 5);
        g.check("fstat", &alloc::format!("(call $fstat {F} (i32.const {STAT}))"), 0);
        g.check("fstat type", &ld8(STAT + 16), i32::from(filetype::REGULAR_FILE));
        g.check("fstat size", &ld64(STAT + 32), 11);
        g.check("set size 3", &alloc::format!("(call $setsize {F} (i64.const 3))"), 0);
        g.check("fstat again", &alloc::format!("(call $fstat {F} (i32.const {STAT}))"), 0);
        g.check("size 3", &ld64(STAT + 32), 3);
        g.check("seek 0 again", &alloc::format!("(call $seek {F} (i64.const 0) (i32.const 0) (i32.const {OFF}))"), 0);
        g.iov_read(16);
        g.check("read all", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("3 bytes", &ld(NW), 3);
        g.check("the pwrite landed", &ld8(BUF), i32::from(b'J'));
        g.check("seek before 0", &alloc::format!("(call $seek {F} (i64.const -1) (i32.const 0) (i32.const {OFF}))"), e::INVAL);
        g.check("bad whence", &alloc::format!("(call $seek {F} (i64.const 0) (i32.const 9) (i32.const {OFF}))"), e::INVAL);
        g.check("close", &alloc::format!("(call $close {F})"), 0);
        g.check("close again", &alloc::format!("(call $close {F})"), e::BADF);

        g.open("excl on existing", "(i32.const 3)", b"d/f.txt", oflags::CREAT | oflags::EXCL, ALL, 0, e::EXIST);
        g.open("missing", "(i32.const 3)", b"missing", 0, ALL, 0, e::NOENT);
        g.open("through a file", "(i32.const 3)", b"d/f.txt/x", 0, ALL, 0, e::NOTDIR);
        g.open("trailing slash on a file", "(i32.const 3)", b"d/f.txt/", 0, ALL, 0, e::NOTDIR);
        g.open("up and out", "(i32.const 3)", b"../escape", 0, ALL, 0, e::NOTCAPABLE);
        g.open("down, up and out", "(i32.const 3)", b"d/../../x", 0, ALL, 0, e::NOTCAPABLE);
        g.open("a NUL", "(i32.const 3)", b"a\0b", 0, ALL, 0, e::INVAL);
        g.open("a drive", "(i32.const 3)", b"c:x", 0, ALL, 0, e::NOTCAPABLE);
        g.open("a file as a directory", "(i32.const 3)", b"d/f.txt", oflags::DIRECTORY, ALL, 0, e::NOTDIR);
        g.open("no directory", "(i32.const 3)", b"nope", oflags::DIRECTORY, ALL, 0, e::NOENT);

        g.open("open d", "(i32.const 3)", b"d", oflags::DIRECTORY, ALL, 0, 0);
        g.raw("(global.set $g (global.get $f))");
        g.check(
            "readdir d",
            &alloc::format!("(call $readdir {G} (i32.const {DIRENTS}) (i32.const 512) (i64.const 0) (i32.const {NW}))"),
            0,
        );
        // `.` (24 + 1), `..` (24 + 2), `f.txt` (24 + 5).
        g.check("listing length", &ld(NW), 80);
        g.check("third name length", &ld(DIRENTS + 24 + 1 + 24 + 2 + 16), 5);
        g.check("third type", &ld8(DIRENTS + 24 + 1 + 24 + 2 + 20), i32::from(filetype::REGULAR_FILE));
        g.check(
            "readdir from cookie 2",
            &alloc::format!("(call $readdir {G} (i32.const {DIRENTS}) (i32.const 512) (i64.const 2) (i32.const {NW}))"),
            0,
        );
        g.check("one entry", &ld(NW), 29);
        g.check("seek a directory", &alloc::format!("(call $seek {G} (i64.const 0) (i32.const 0) (i32.const {OFF}))"), e::SPIPE);
        g.iov_read(4);
        g.check("read a directory", &alloc::format!("(call $read {G} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), e::BADF);
        g.open("open from d", G, b"f.txt", 0, ALL, 0, 0);
        g.check("close it", &alloc::format!("(call $close {F})"), 0);
        g.open("above d", G, b"../d/f.txt", 0, ALL, 0, e::NOTCAPABLE);
        g.check("close d", &alloc::format!("(call $close {G})"), 0);

        let p = g.s(b"d/f.txt");
        g.check("stat path", &alloc::format!("(call $pstat (i32.const 3) (i32.const 0) {p} (i32.const {STAT}))"), 0);
        g.check("its type", &ld8(STAT + 16), i32::from(filetype::REGULAR_FILE));
        g.check("its size", &ld64(STAT + 32), 3);
        let p = g.s(b"d");
        g.check("stat a directory", &alloc::format!("(call $pstat (i32.const 3) (i32.const 0) {p} (i32.const {STAT}))"), 0);
        g.check("a directory", &ld8(STAT + 16), i32::from(filetype::DIRECTORY));
        let p = g.s(b"nope");
        g.check("stat missing", &alloc::format!("(call $pstat (i32.const 3) (i32.const 0) {p} (i32.const {STAT}))"), e::NOENT);

        let (a, b) = (g.s(b"d/f.txt"), g.s(b"g.txt"));
        g.check("rename", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 3) {b})"), 0);
        let p = g.s(b"d/f.txt");
        g.check("old name gone", &alloc::format!("(call $pstat (i32.const 3) (i32.const 0) {p} (i32.const {STAT}))"), e::NOENT);
        let p = g.s(b"g.txt");
        g.check("new name there", &alloc::format!("(call $pstat (i32.const 3) (i32.const 0) {p} (i32.const {STAT}))"), 0);
        let (a, b) = (g.s(b"nope"), g.s(b"x"));
        g.check("rename missing", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 3) {b})"), e::NOENT);
        let d = g.s(b"d");
        g.check("rmdir d", &alloc::format!("(call $rmdir (i32.const 3) {d})"), 0);
        let d = g.s(b"d");
        g.check("rmdir d again", &alloc::format!("(call $rmdir (i32.const 3) {d})"), e::NOENT);

        let d = g.s(b"e");
        g.check("mkdir e", &alloc::format!("(call $mkdir (i32.const 3) {d})"), 0);
        g.open("create e/x", "(i32.const 3)", b"e/x", oflags::CREAT, ALL, 0, 0);
        g.check("close e/x", &alloc::format!("(call $close {F})"), 0);
        let d = g.s(b"e");
        g.check("rmdir non-empty", &alloc::format!("(call $rmdir (i32.const 3) {d})"), e::NOTEMPTY);
        let d = g.s(b"e");
        g.check("unlink a directory", &alloc::format!("(call $unlink (i32.const 3) {d})"), e::ISDIR);
        let d = g.s(b"e/x");
        g.check("unlink e/x", &alloc::format!("(call $unlink (i32.const 3) {d})"), 0);
        let d = g.s(b"e/x");
        g.check("unlink e/x again", &alloc::format!("(call $unlink (i32.const 3) {d})"), e::NOENT);
        let d = g.s(b"e");
        g.check("rmdir e", &alloc::format!("(call $rmdir (i32.const 3) {d})"), 0);
        let d = g.s(b"g.txt");
        g.check("rmdir a file", &alloc::format!("(call $rmdir (i32.const 3) {d})"), e::NOTDIR);

        g.open("read-only open", "(i32.const 3)", b"g.txt", 0, rights::FD_READ, 0, 0);
        g.iov(b"x");
        g.check("write without the right", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), e::NOTCAPABLE);
        g.check("widen rights", &alloc::format!("(call $setrights {F} (i64.const {ALL}) (i64.const 0))"), e::NOTCAPABLE);
        g.check("narrow to none", &alloc::format!("(call $setrights {F} (i64.const 0) (i64.const 0))"), 0);
        g.iov_read(4);
        g.check("read without the right", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), e::NOTCAPABLE);
        g.check("close ro", &alloc::format!("(call $close {F})"), 0);
        g.open("truncate read-only", "(i32.const 3)", b"g.txt", oflags::TRUNC, rights::FD_READ, 0, e::INVAL);

        g.open("append open", "(i32.const 3)", b"g.txt", 0, ALL, fdflags::APPEND, 0);
        g.iov(b"Z");
        g.check("append write", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("fstat appended", &alloc::format!("(call $fstat {F} (i32.const {STAT}))"), 0);
        g.check("grew by one", &ld64(STAT + 32), 4);
        g.check("fdstat", &alloc::format!("(call $fdstat {F} (i32.const {STAT}))"), 0);
        g.check("APPEND shown", &alloc::format!("(i32.load16_u (i32.const {}))", STAT + 2), i32::from(fdflags::APPEND));
        g.check("APPEND off", &alloc::format!("(call $setflags {F} (i32.const 0))"), 0);
        g.check("fdstat again", &alloc::format!("(call $fdstat {F} (i32.const {STAT}))"), 0);
        g.check("no flags", &alloc::format!("(i32.load16_u (i32.const {}))", STAT + 2), 0);
        g.check("close append", &alloc::format!("(call $close {F})"), 0);

        let (a, b) = (g.s(b"g.txt"), g.s(b"h.txt"));
        g.check("link", &alloc::format!("(call $link (i32.const 3) (i32.const 0) {a} (i32.const 3) {b})"), 0);
        let (a, b) = (g.s(b"g.txt"), g.s(b"h.txt"));
        g.check("link onto a name", &alloc::format!("(call $link (i32.const 3) (i32.const 0) {a} (i32.const 3) {b})"), e::EXIST);
        let d = g.s(b"g.txt");
        g.check("unlink the first name", &alloc::format!("(call $unlink (i32.const 3) {d})"), 0);
        let p = g.s(b"h.txt");
        g.check("the second keeps it", &alloc::format!("(call $pstat (i32.const 3) (i32.const 0) {p} (i32.const {STAT}))"), 0);
        g.check("all of it", &ld64(STAT + 32), 4);

        g.open("open h", "(i32.const 3)", b"h.txt", 0, ALL, 0, 0);
        g.check("seek past the end", &alloc::format!("(call $seek {F} (i64.const 100) (i32.const 0) (i32.const {OFF}))"), 0);
        g.iov_read(4);
        g.check("read at the end", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("nothing", &ld(NW), 0);
        g.iov(b"Q");
        g.check("write past the end", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("fstat sparse", &alloc::format!("(call $fstat {F} (i32.const {STAT}))"), 0);
        g.check("the gap counts", &ld64(STAT + 32), 101);
        g.check("renumber onto 9", &alloc::format!("(call $renumber {F} (i32.const 9))"), 0);
        g.check("old number gone", &alloc::format!("(call $fstat {F} (i32.const {STAT}))"), e::BADF);
        g.check("new number works", &alloc::format!("(call $fstat (i32.const 9) (i32.const {STAT}))"), 0);
        g.check("close 9", "(call $close (i32.const 9))", 0);

        g.open("empty path: the directory", "(i32.const 3)", b"", 0, ALL, 0, 0);
        g.check("a directory fd", &alloc::format!("(call $fdstat {F} (i32.const {STAT}))"), 0);
        g.check("its type", &ld8(STAT), i32::from(filetype::DIRECTORY));
        g.check("close it", &alloc::format!("(call $close {F})"), 0);

        g.check("prestat 3", &alloc::format!("(call $prestat (i32.const 3) (i32.const {STAT}))"), 0);
        g.check("name length", &ld(STAT + 4), 4);
        g.check("prestat name", &alloc::format!("(call $prestat_name (i32.const 3) (i32.const {BUF}) (i32.const 4))"), 0);
        g.check("name[1]", &ld8(BUF + 1), i32::from(b's'));
        g.check("prestat 4: none", &alloc::format!("(call $prestat (i32.const 4) (i32.const {STAT}))"), e::BADF);
        g.check("fdstat 3", &alloc::format!("(call $fdstat (i32.const 3) (i32.const {STAT}))"), 0);
        g.check("a directory", &ld8(STAT), i32::from(filetype::DIRECTORY));
        g
    }

    /// The owner's design (shape B): the rules stay in the core, so a guest gets the same answers from a virtual
    /// directory as from a host one. One guest, every call checked against its expected answer, run on each.
    #[test]
    fn a_guest_sees_the_same_answers_from_a_virtual_and_a_host_directory() {
        let g = shared_script();
        let s = Scratch::new("vfs-diff");
        g.require(WasiCtx::deterministic([1; 32]).with_preopen(&s.0, "/sbx", ALL).expect("preopen"), "host directory");
        let v = VirtualDir::new();
        g.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/sbx", ALL), "virtual directory");
        // And what is left is the same: one file, `h.txt`, 101 bytes.
        let host: Vec<String> = std::fs::read_dir(&s.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(host, ["h.txt"]);
        assert_eq!(v.entries(), [VirtualEntry { path: "h.txt".into(), is_dir: false, size: 101 }]);
        let want = std::fs::read(s.join("h.txt")).unwrap();
        assert_eq!(v.read_file("h.txt").unwrap(), want);
        assert_eq!(&want[..4], b"JelZ");
    }

    #[test]
    fn the_embedder_puts_files_in_and_takes_them_out() {
        let v = VirtualDir::new();
        v.write_file("/in/data.txt", b"from the host").unwrap();
        let mut g = Guest::new();
        g.open("open the host's file", "(i32.const 3)", b"in/data.txt", 0, ALL, 0, 0);
        g.iov_read(64);
        g.check("read it", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("all of it", &alloc::format!("(i32.load (i32.const {NW}))"), 13);
        g.open("make one", "(i32.const 3)", b"out.txt", oflags::CREAT, ALL, 0, 0);
        g.iov(b"from the guest");
        g.check("write it", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL), "virtual");
        assert_eq!(v.read_file("out.txt").unwrap(), b"from the guest");
        assert_eq!(
            v.entries().iter().map(|e| (e.path.as_str(), e.is_dir, e.size)).collect::<Vec<_>>(),
            [("in", true, 0), ("in/data.txt", false, 13), ("out.txt", false, 14)]
        );
        v.remove("in").unwrap();
        assert_eq!(v.read_file("in/data.txt"), Err(e::NOENT));
        assert_eq!(v.read_file("../x"), Err(e::INVAL), "a host path cannot climb either");
        assert_eq!(v.write_file("/", b""), Err(e::INVAL), "no name");
        assert_eq!(v.write_file("out.txt/x", b""), Err(e::NOTDIR));
        v.create_dir_all("a/b/c").unwrap();
        assert_eq!(v.write_file("a/b", b""), Err(e::ISDIR));
    }

    /// The owner's D2: one tree for every guest in a runner, so what one writes the next reads.
    #[test]
    fn two_guests_given_one_tree_see_each_others_files() {
        let v = VirtualDir::new();
        let mut w = Guest::new();
        w.open("create", "(i32.const 3)", b"shared.txt", oflags::CREAT, ALL, 0, 0);
        w.iov(b"one");
        w.check("write", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        w.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL), "writer");
        let mut r = Guest::new();
        r.open("open", "(i32.const 3)", b"shared.txt", 0, ALL, 0, 0);
        r.iov_read(8);
        r.check("read", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        r.check("three bytes", &alloc::format!("(i32.load (i32.const {NW}))"), 3);
        r.require(WasiCtx::deterministic([2; 32]).with_virtual_preopen(&v.clone(), "/", ALL), "reader");
    }

    /// A tree's limit holds against a guest: a write that fits in part writes that part, then NOSPC; a resize
    /// past it is NOSPC; and nothing the guest asked for was allocated first.
    #[test]
    fn a_guest_cannot_grow_a_tree_past_its_limit() {
        let v = VirtualDir::with_limit(NODE_COST * 2 + 1 + 10);
        let mut g = Guest::new();
        g.open("create f", "(i32.const 3)", b"f", oflags::CREAT, ALL, 0, 0);
        g.iov(b"0123456789abcdef");
        g.check("write 16, 10 fit", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("10 written", &alloc::format!("(i32.load (i32.const {NW}))"), 10);
        g.check("then NOSPC", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), e::NOSPC);
        g.check("a huge size", &alloc::format!("(call $setsize {F} (i64.const 0x7fffffffffff))"), e::NOSPC);
        g.check("shrink", &alloc::format!("(call $setsize {F} (i64.const 2))"), 0);
        g.check("back to the end", &alloc::format!("(call $seek {F} (i64.const 0) (i32.const 2) (i32.const {OFF}))"), 0);
        g.check("room again", &alloc::format!("(call $write {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("8 more", &alloc::format!("(i32.load (i32.const {NW}))"), 8);
        let d = g.s(b"dir");
        g.check("no room for a node", &alloc::format!("(call $mkdir (i32.const 3) {d})"), e::NOSPC);
        g.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL), "limited");
        assert_eq!(v.used(), v.limit());
        assert_eq!(v.write_file("g", b"x"), Err(e::NOSPC), "the host's own writes count too");
    }

    /// As on a host: an fd on a file keeps it readable after its last name goes, and the tree frees it (and the
    /// bytes it held) only when that fd closes.
    #[test]
    fn an_unlinked_file_lives_until_its_fd_closes() {
        let v = VirtualDir::new();
        v.write_file("f", b"kept").unwrap();
        let before = v.used();
        let mut g = Guest::new();
        g.open("open f", "(i32.const 3)", b"f", 0, ALL, 0, 0);
        let p = g.s(b"f");
        g.check("unlink it", &alloc::format!("(call $unlink (i32.const 3) {p})"), 0);
        g.iov_read(8);
        g.check("still reads", &alloc::format!("(call $read {F} (i32.const {IOV}) (i32.const 1) (i32.const {NW}))"), 0);
        g.check("4 bytes", &alloc::format!("(i32.load (i32.const {NW}))"), 4);
        g.check("fstat: no links", &alloc::format!("(call $fstat {F} (i32.const {STAT}))"), 0);
        g.check("nlink 0", &alloc::format!("(i32.load (i32.const {}))", STAT + 24), 0);
        let sh = g.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL), "virtual");
        assert_eq!(v.read_file("f"), Err(e::NOENT));
        assert_eq!(v.used(), before - 1, "only the name went; the node and its bytes stay while the fd is open");
        sh.borrow_mut().close_fds();
        assert_eq!(v.used(), NODE_COST, "freed with the fd: only the root is left");
    }

    #[test]
    fn what_a_tree_does_not_have_is_refused_plainly() {
        let v = VirtualDir::new();
        v.write_file("f", b"").unwrap();
        v.create_dir_all("a/b").unwrap();
        let mut g = Guest::new();
        let (t, l) = (g.s(b"f"), g.s(b"link"));
        g.check("symlink: NOTSUP", &alloc::format!("(call $symlink {t} (i32.const 3) {l})"), e::NOTSUP);
        let (t, l) = (g.s(b"../out"), g.s(b"link"));
        g.check("an escaping one: still NOTCAPABLE first", &alloc::format!("(call $symlink {t} (i32.const 3) {l})"), e::NOTCAPABLE);
        let p = g.s(b"f");
        g.check("readlink a file", &alloc::format!("(call $readlink (i32.const 3) {p} (i32.const {BUF}) (i32.const 16) (i32.const {NW}))"), e::INVAL);
        let p = g.s(b"nope");
        g.check("readlink nothing", &alloc::format!("(call $readlink (i32.const 3) {p} (i32.const {BUF}) (i32.const 16) (i32.const {NW}))"), e::NOENT);
        let (a, b) = (g.s(b"a"), g.s(b"a/b/c"));
        g.check("a directory under itself", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 3) {b})"), e::INVAL);
        let (a, b) = (g.s(b"a"), g.s(b"z"));
        g.check("hard link a directory", &alloc::format!("(call $link (i32.const 3) (i32.const 0) {a} (i32.const 3) {b})"), e::PERM);
        let p = g.s(b".");
        g.check("rmdir .", &alloc::format!("(call $rmdir (i32.const 3) {p})"), e::INVAL);
        let (a, b) = (g.s(b"a/b"), g.s(b"b2"));
        g.check("move a directory up", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 3) {b})"), 0);
        let (a, b) = (g.s(b"f"), g.s(b"b2"));
        g.check("a file onto a directory", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 3) {b})"), e::ISDIR);
        let (a, b) = (g.s(b"b2"), g.s(b"f"));
        g.check("a directory onto a file", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 3) {b})"), e::NOTDIR);
        g.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL), "virtual");
        assert!(v.entries().iter().any(|e| e.path == "b2" && e.is_dir));
    }

    /// A rename or link between a virtual directory and a host one is XDEV, as between two filesystems: nothing
    /// crosses, in either direction.
    #[test]
    fn nothing_moves_between_a_virtual_and_a_host_directory() {
        let s = Scratch::new("vfs-xdev");
        std::fs::write(s.join("h"), b"host").unwrap();
        let v = VirtualDir::new();
        v.write_file("v", b"virtual").unwrap();
        let mut g = Guest::new();
        let (a, b) = (g.s(b"v"), g.s(b"moved"));
        g.check("virtual to host", &alloc::format!("(call $rename (i32.const 4) {a} (i32.const 3) {b})"), e::XDEV);
        let (a, b) = (g.s(b"h"), g.s(b"moved"));
        g.check("host to virtual", &alloc::format!("(call $rename (i32.const 3) {a} (i32.const 4) {b})"), e::XDEV);
        let (a, b) = (g.s(b"h"), g.s(b"moved"));
        g.check("link host to virtual", &alloc::format!("(call $link (i32.const 3) (i32.const 0) {a} (i32.const 4) {b})"), e::XDEV);
        let (a, b) = (g.s(b"v"), g.s(b"moved"));
        g.check("to an fd that is not open", &alloc::format!("(call $rename (i32.const 4) {a} (i32.const 7) {b})"), e::BADF);
        let ctx = WasiCtx::deterministic([1; 32]).with_preopen(&s.0, "/h", ALL).expect("preopen").with_virtual_preopen(&v, "/v", ALL);
        g.require(ctx, "mixed");
        assert_eq!(std::fs::read(s.join("h")).unwrap(), b"host");
        assert_eq!(v.read_file("v").unwrap(), b"virtual");
    }

    /// A removed node's number is reused only once nothing holds it, so an fd never comes to name a newer file.
    #[test]
    fn an_fd_on_a_removed_directory_never_names_a_newer_one() {
        let v = VirtualDir::new();
        v.create_dir_all("d").unwrap();
        let mut g = Guest::new();
        g.open("open d", "(i32.const 3)", b"d", oflags::DIRECTORY, ALL, 0, 0);
        g.raw("(global.set $g (global.get $f))");
        let p = g.s(b"d");
        g.check("remove d", &alloc::format!("(call $rmdir (i32.const 3) {p})"), 0);
        let p = g.s(b"new");
        g.check("make another", &alloc::format!("(call $mkdir (i32.const 3) {p})"), 0);
        g.open("create in the removed one", G, b"x", oflags::CREAT, ALL, 0, e::NOENT);
        g.check(
            "list the removed one",
            &alloc::format!("(call $readdir {G} (i32.const {DIRENTS}) (i32.const 512) (i64.const 0) (i32.const {NW}))"),
            0,
        );
        g.check("only . and ..", &alloc::format!("(i32.load (i32.const {NW}))"), 51);
        g.require(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL), "virtual");
        assert!(v.entries().iter().all(|e| e.path == "new"));
    }

    /// The host's own calls walk iteratively: a tree deeper than any stack could recurse is made, listed and
    /// removed (the runner's stack is 256 KiB).
    #[test]
    fn a_very_deep_tree_is_made_listed_and_removed() {
        let v = VirtualDir::new();
        let deep = alloc::vec!["d"; 20_000].join("/");
        v.write_file(&alloc::format!("{deep}/leaf"), b"!").unwrap();
        assert_eq!(v.entries().len(), 20_001);
        v.remove("d").unwrap();
        assert!(v.entries().is_empty());
        assert_eq!(v.used(), NODE_COST);
    }

    /// Preview 0 (`wasi_unstable`) reads a virtual file's `filestat` in its own layout: the size at 24.
    #[test]
    fn preview_0_stats_a_virtual_file_in_its_own_layout() {
        let v = VirtualDir::new();
        v.write_file("f", b"12345").unwrap();
        let src = r#"(module
            (import "wasi_unstable" "path_filestat_get" (func $st (param i32 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "f")
            (func (export "size") (result i64)
              (drop (call $st (i32.const 3) (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 64)))
              (i64.load (i32.const 88))))"#;
        let bytes = crate::wat::assemble(src.as_bytes()).expect("assemble");
        let md = crate::module::decode(&bytes).expect("decode");
        let sh = shared(WasiCtx::deterministic([1; 32]).with_virtual_preopen(&v, "/", ALL));
        let mut linker = crate::linker::Linker::new();
        crate::wasi::define_namespaces(&mut linker, &sh);
        let mut store = crate::interp::Store::with_limits(crate::interp::ResourceLimits::default());
        let id = linker.instantiate(&mut store, md).expect("link").expect("instantiate");
        let r = store.invoke(id, "size", &[]).expect("size");
        assert_eq!(crate::interp::as_i64(r[0]), 5);
    }
}
