//! **EXPERIMENTAL (W19, owner 2026-12-17): wasmrt as a lean runner inside a JavaScript host.**
//!
//! Built for `wasm32-wasip1`, this crate is a wasm module that runs OTHER wasm modules: the host (a browser,
//! Deno, Bun) loads it once and hands it guest modules through a small set of exports. Nothing here is a
//! released surface; its shape is the experiment.
//!
//! **The exchange buffer.** Every value crosses through one buffer the runner owns: the host asks for it with
//! [`wr_buffer`], writes into the runner's memory at the returned address, then calls. Results come back the
//! same way. This keeps the crate free of raw-pointer code: the only `unsafe` is the `no_mangle` attribute
//! on each export, which edition 2024 spells `#[unsafe(no_mangle)]`.
//!
//! **Linking, as the CLI's `--preload` (contract v51).** Every instance lives in ONE store, so a module can
//! import another's exports: [`wr_define`] publishes an instance under a name, and every module instantiated
//! after it may import from that name. Because the store is shared, [`wr_drop`] only forgets a handle; the
//! memory comes back with [`wr_reset`], which empties the store.
//!
//! **The guest's WASI** goes through `wasmrt-core`'s WASI, which on `wasm32-wasip1` calls the host's
//! `wasi_snapshot_preview1` imports through Rust's `std` for the clocks, random bytes and the streams.
//!
//! **Files: one virtual directory per runner** (W19 step 3, phase 1; the owner's D1 and D2, 2026-12-18). Every WASI
//! guest is given the runner's in-memory tree as `/`, read-write, so what one guest writes the next reads; the host
//! fills it and reads it back with the `wr_fs_*` exports. The tree outlives [`wr_reset`] (that empties the store,
//! not the files); [`wr_fs_remove`] of `/`'s entries empties it.
//!
//! | export | what it does |
//! | --- | --- |
//! | `wr_buffer(len) -> ptr` | the exchange buffer, `len` bytes, zeroed |
//! | `wr_buffer_at() -> u64` | the buffer's address (low 32 bits) and length (high 32), after a call refilled it |
//! | `wr_set_args(len)` | the next WASI instance's argv: the buffer's first `len` bytes, NUL-separated |
//! | `wr_instantiate(len, wasi) -> handle` | instantiate the module in the buffer's first `len` bytes; `wasi` 1 links WASI; < 0 on error |
//! | `wr_define(handle, name_len) -> ok` | publish the instance's exports under the name in the buffer's first `name_len` bytes |
//! | `wr_call(handle, name_len, nargs) -> n` | call the export named by the buffer's first `name_len` bytes with `nargs` 8-byte arguments after it; results (8 bytes each) go to the buffer's start; < 0 on a trap |
//! | `wr_exit_code(handle) -> code` | a WASI guest's `proc_exit` status, or -1 when it has none |
//! | `wr_memory_size(handle) -> bytes` | the guest's memory 0 |
//! | `wr_memory_read(handle, offset, len) -> ok` / `wr_memory_write(...)` | copy between the guest's memory and the buffer |
//! | `wr_drop(handle)` | forget a handle (its memory returns at `wr_reset`) |
//! | `wr_reset()` | empty the store: every instance, name and handle |
//! | `wr_error() -> len` | the last error's message, written to the buffer |
//! | `wr_fs_put(path_len, data_len) -> ok` | write the file named by the buffer's first `path_len` bytes with the `data_len` after them, making missing directories |
//! | `wr_fs_get(path_len) -> ok` | the file's bytes, to the buffer |
//! | `wr_fs_mkdir(path_len) -> ok` | make the directory and any missing parents |
//! | `wr_fs_remove(path_len) -> ok` | remove the file, or the directory and all beneath it |
//! | `wr_fs_list() -> n` | every entry, to the buffer: per entry a kind byte (1 a directory), the size (u64), the path's length (u32), the path |
#![deny(unsafe_code)]

use std::cell::RefCell;

use wasmrt_core::features::Features;
use wasmrt_core::interp::{self, InstanceId, Store, Value};
use wasmrt_core::linker::Linker;
use wasmrt_core::module::{self, Extern};
use wasmrt_core::types::ValType;
use wasmrt_core::wasi::vfs::VirtualDir;
use wasmrt_core::wasi::{self, SharedCtx, WasiCtx};

struct Slot {
    id: InstanceId,
    wasi: Option<SharedCtx>,
    funcs: Vec<(String, u32, Vec<ValType>, Vec<ValType>)>,
}

#[derive(Default)]
struct State {
    buffer: Vec<u8>,
    args: Vec<Vec<u8>>,
    /// Every instance, in one store so they can link; made at the first instantiation.
    store: Option<Store>,
    /// The names `wr_define` published, in order.
    names: Vec<(String, InstanceId)>,
    slots: Vec<Option<Slot>>,
    /// Handles given out before the last `wr_reset`: a handle is `retired + index + 1`, so one from before a
    /// reset never names an instance made after it (it is "no instance", not the new one).
    retired: usize,
    error: String,
    /// The files every WASI guest sees as `/` (one tree per runner).
    fs: VirtualDir,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn fail(s: &mut State, msg: String) -> i32 {
    s.error = msg;
    -1
}

/// The exchange buffer, `len` bytes, zeroed; its address in the runner's memory.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_buffer(len: u32) -> usize {
    with(|s| {
        s.buffer.clear();
        s.buffer.resize(len as usize, 0);
        s.buffer.as_mut_ptr() as usize
    })
}

/// The exchange buffer's current address and length (packed: address in the low 32 bits), after a call refilled it.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_buffer_at() -> u64 {
    with(|s| (s.buffer.as_ptr() as u64 & 0xffff_ffff) | ((s.buffer.len() as u64) << 32))
}

/// The next WASI instance's argv: the buffer's first `len` bytes, NUL-separated.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_set_args(len: u32) {
    with(|s| {
        let len = (len as usize).min(s.buffer.len());
        s.args = s.buffer[..len].split(|&b| b == 0).map(<[u8]>::to_vec).collect();
    });
}

/// Instantiate the module in the buffer's first `len` bytes, linked against every name `wr_define` published.
/// `wasi` 1 also links WASI preview 1, as the fallback for any other function import.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_instantiate(len: u32, wasi_on: u32) -> i32 {
    with(|s| {
        let len = (len as usize).min(s.buffer.len());
        let md = match module::parse(&s.buffer[..len]).map(|p| p.validate(&Features::all())) {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => return fail(s, format!("invalid module: {e:?}")),
            Err(e) => return fail(s, format!("decode failed: {e}")),
        };
        let funcs = md
            .exports
            .iter()
            .filter_map(|e| match &e.ty {
                Extern::Func(ft) => Some((e.name.clone(), e.index, ft.params.clone(), ft.results.clone())),
                _ => None,
            })
            .collect();
        let mut linker = Linker::new();
        for (name, id) in &s.names {
            linker.define_instance(name, *id);
        }
        let ctx = if wasi_on == 0 {
            None
        } else {
            let Some(ctx) = WasiCtx::new() else {
                return fail(s, "no entropy for the guest's RNG".into());
            };
            let ctx = ctx.with_args(core::mem::take(&mut s.args)).with_virtual_preopen(
                &s.fs,
                "/",
                wasi::fs::rights::READ_WRITE,
            );
            let shared = wasi::shared(ctx);
            wasi::add_to_linker(&mut linker, &shared);
            Some(shared)
        };
        let store = s.store.get_or_insert_with(|| Store::with_limits(interp::ResourceLimits::default()));
        match linker.instantiate(store, md) {
            Ok(Ok(id)) => {
                s.slots.push(Some(Slot { id, wasi: ctx, funcs }));
                match i32::try_from(s.retired + s.slots.len()) {
                    Ok(h) => h,
                    Err(_) => fail(s, "no handle left: every handle up to i32::MAX was given out (a reset does not reuse them)".into()),
                }
            }
            Ok(Err(e)) => fail(s, format!("instantiation failed: {e}")),
            Err(e) => fail(s, format!("cannot link: {e}")),
        }
    })
}

/// The index in `slots` of a handle given out since the last reset (every handle lookup goes through this).
fn index(retired: usize, handle: i32) -> Option<usize> {
    usize::try_from(handle).ok()?.checked_sub(1)?.checked_sub(retired)
}

fn slot(slots: &mut [Option<Slot>], retired: usize, handle: i32) -> Option<&mut Slot> {
    let i = index(retired, handle)?;
    slots.get_mut(i)?.as_mut()
}

/// Publish an instance's exports under the name in the buffer's first `name_len` bytes, for every module
/// instantiated after this. A name published again now means the newer instance.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_define(handle: i32, name_len: u32) -> i32 {
    with(|s| {
        let name_len = (name_len as usize).min(s.buffer.len());
        let name = String::from_utf8_lossy(&s.buffer[..name_len]).into_owned();
        let Some(id) = slot(&mut s.slots, s.retired, handle).map(|sl| sl.id) else {
            return fail(s, format!("no instance {handle}"));
        };
        s.names.retain(|(n, _)| *n != name);
        s.names.push((name, id));
        0
    })
}

fn to_value(raw: u64, ty: ValType) -> Value {
    match ty {
        ValType::I32 | ValType::F32 => Value::from(raw as u32),
        _ => Value::from(raw),
    }
}

/// Call an export: name and `nargs` 8-byte little-endian arguments in the buffer; results replace them.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_call(handle: i32, name_len: u32, nargs: u32) -> i32 {
    with(|s| {
        let (name_len, nargs) = (name_len as usize, nargs as usize);
        let need = nargs.checked_mul(8).and_then(|n| n.checked_add(name_len));
        if need.is_none_or(|need| s.buffer.len() < need) {
            return fail(s, "the buffer is shorter than the call".into());
        }
        let name = String::from_utf8_lossy(&s.buffer[..name_len]).into_owned();
        let raw: Vec<u64> = (0..nargs)
            .map(|i| {
                let at = name_len + i * 8;
                u64::from_le_bytes(s.buffer[at..at + 8].try_into().unwrap_or([0; 8]))
            })
            .collect();
        let State { buffer, store, slots, retired, .. } = &mut *s;
        let (Some(sl), Some(store)) = (slot(slots, *retired, handle), store.as_mut()) else {
            return fail(s, format!("no instance {handle}"));
        };
        let Some((_, index, params, _)) = sl.funcs.iter().find(|f| f.0 == name).cloned() else {
            return fail(s, format!("no exported function `{name}`"));
        };
        if params.len() != nargs {
            return fail(s, format!("`{name}` takes {} argument(s), got {nargs}", params.len()));
        }
        let args: Vec<Value> = raw.iter().zip(&params).map(|(&r, &t)| to_value(r, t)).collect();
        match store.invoke_index(sl.id, index, &args) {
            Ok(results) => {
                let n = results.len();
                buffer.clear();
                for v in results {
                    buffer.extend_from_slice(&(v as u64).to_le_bytes());
                }
                i32::try_from(n).unwrap_or(-1)
            }
            // A WASI `proc_exit` unwinds as a trap; the host reads the status with `wr_exit_code`.
            Err(e) => {
                let exited = sl.wasi.as_ref().is_some_and(|w| w.borrow().exit_code().is_some());
                if exited { -2 } else { fail(s, format!("trap: {e}")) }
            }
        }
    })
}

/// A WASI guest's `proc_exit` status, or -1.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_exit_code(handle: i32) -> i32 {
    with(|s| slot(&mut s.slots, s.retired, handle).and_then(|sl| sl.wasi.as_ref()?.borrow().exit_code()).unwrap_or(-1))
}

/// The guest's memory 0, in bytes (0 when it has none).
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_memory_size(handle: i32) -> u32 {
    with(|s| {
        let State { store, slots, retired, .. } = &mut *s;
        let len = slot(slots, *retired, handle).and_then(|sl| store.as_ref()?.memory(sl.id, 0)).map(|m| m.bytes.len());
        len.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    })
}

fn copy(handle: i32, offset: u32, len: u32, to_guest: bool) -> i32 {
    with(|s| {
        let (offset, len) = (offset as usize, len as usize);
        if to_guest && s.buffer.len() < len {
            return fail(s, "the buffer is shorter than the write".into());
        }
        let State { buffer, store, slots, retired, .. } = &mut *s;
        let (Some(sl), Some(store)) = (slot(slots, *retired, handle), store.as_mut()) else {
            return fail(s, format!("no instance {handle}"));
        };
        let range = offset.checked_add(len).map(|end| offset..end);
        let ok = match store.memory_mut(sl.id, 0).and_then(|m| m.bytes.get_mut(range?)) {
            // Sized only once the range is known to be in the guest's memory, so `len` cannot make the
            // runner allocate more than the guest holds.
            Some(b) if !to_guest => {
                buffer.clear();
                buffer.extend_from_slice(b);
                true
            }
            Some(b) => {
                b.copy_from_slice(&buffer[..len]);
                true
            }
            None => false,
        };
        if ok { 0 } else { fail(s, "out of bounds".into()) }
    })
}

/// Copy `len` bytes of the guest's memory at `offset` into the buffer.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_memory_read(handle: i32, offset: u32, len: u32) -> i32 {
    copy(handle, offset, len, false)
}

/// Copy the buffer's first `len` bytes into the guest's memory at `offset`.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_memory_write(handle: i32, offset: u32, len: u32) -> i32 {
    copy(handle, offset, len, true)
}

/// Forget a handle. Its instance stays in the shared store (a name may still point at it) until [`wr_reset`].
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_drop(handle: i32) {
    with(|s| {
        if let Some(i) = index(s.retired, handle)
            && let Some(slot) = s.slots.get_mut(i)
        {
            *slot = None;
        }
    });
}

/// Empty the store: every instance, published name and handle. Their memory returns to the runner.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_reset() {
    with(|s| {
        s.store = None;
        s.names.clear();
        s.retired = s.retired.saturating_add(s.slots.len());
        s.slots.clear();
    });
}

/// The last error's message, written to the buffer; its length.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_error() -> u32 {
    with(|s| {
        s.buffer = s.error.as_bytes().to_vec();
        u32::try_from(s.buffer.len()).unwrap_or(0)
    })
}

/// The path in the buffer's first `len` bytes (UTF-8, `/`-separated from the tree's root).
fn path_in(s: &State, len: u32) -> Result<String, String> {
    let len = (len as usize).min(s.buffer.len());
    String::from_utf8(s.buffer[..len].to_vec()).map_err(|_| "the path is not UTF-8".to_string())
}

/// A file call's errno, as a message.
fn fs_fail(s: &mut State, what: &str, path: &str, errno: i32) -> i32 {
    let why = match errno {
        8 => "not open",
        20 => "already exists",
        28 => "not a path the tree can hold",
        31 => "is a directory",
        44 => "no such file or directory",
        51 => "the tree is full",
        54 => "a parent is a file",
        _ => "refused",
    };
    fail(s, format!("{what} `{path}`: {why} (errno {errno})"))
}

/// Write the file named by the buffer's first `path_len` bytes with the `data_len` bytes after them, making any
/// missing directories; a file there is replaced.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_fs_put(path_len: u32, data_len: u32) -> i32 {
    with(|s| {
        let (p, d) = (path_len as usize, data_len as usize);
        if p.checked_add(d).is_none_or(|n| s.buffer.len() < n) {
            return fail(s, "the buffer is shorter than the path and the data".into());
        }
        let path = match path_in(s, path_len) {
            Ok(p) => p,
            Err(e) => return fail(s, e),
        };
        match s.fs.write_file(&path, &s.buffer[p..p + d]) {
            Ok(()) => 0,
            Err(e) => fs_fail(s, "cannot write", &path, e),
        }
    })
}

/// The bytes of the file named by the buffer's first `path_len` bytes, to the buffer.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_fs_get(path_len: u32) -> i32 {
    with(|s| {
        let path = match path_in(s, path_len) {
            Ok(p) => p,
            Err(e) => return fail(s, e),
        };
        match s.fs.read_file(&path) {
            Ok(bytes) => {
                s.buffer = bytes;
                0
            }
            Err(e) => fs_fail(s, "cannot read", &path, e),
        }
    })
}

/// Make the directory named by the buffer's first `path_len` bytes, and any missing parents.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_fs_mkdir(path_len: u32) -> i32 {
    with(|s| {
        let path = match path_in(s, path_len) {
            Ok(p) => p,
            Err(e) => return fail(s, e),
        };
        match s.fs.create_dir_all(&path) {
            Ok(()) => 0,
            Err(e) => fs_fail(s, "cannot make", &path, e),
        }
    })
}

/// Remove the file named by the buffer's first `path_len` bytes, or the directory and everything beneath it. A
/// guest holding one of them open keeps reading it until it closes it.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_fs_remove(path_len: u32) -> i32 {
    with(|s| {
        let path = match path_in(s, path_len) {
            Ok(p) => p,
            Err(e) => return fail(s, e),
        };
        match s.fs.remove(&path) {
            Ok(()) => 0,
            Err(e) => fs_fail(s, "cannot remove", &path, e),
        }
    })
}

/// Every entry of the tree, to the buffer (each directory before what it holds): per entry a kind byte (1 for a
/// directory), its size (u64 little-endian), its path's length (u32 little-endian), then the path. The count.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_fs_list() -> i32 {
    with(|s| {
        let entries = s.fs.entries();
        s.buffer.clear();
        for e in &entries {
            s.buffer.push(u8::from(e.is_dir));
            s.buffer.extend_from_slice(&e.size.to_le_bytes());
            s.buffer.extend_from_slice(&(e.path.len() as u32).to_le_bytes());
            s.buffer.extend_from_slice(e.path.as_bytes());
        }
        i32::try_from(entries.len()).unwrap_or(i32::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(module (memory 1) (func (export "f") (result i32) i32.const n))`, n below 64.
    fn returning(n: u8) -> Vec<u8> {
        assert!(n < 64);
        let mut m = b"\0asm\x01\0\0\0".to_vec();
        m.extend([1, 5, 1, 0x60, 0, 1, 0x7f]); // type: () -> i32
        m.extend([3, 2, 1, 0]); // func 0: type 0
        m.extend([5, 3, 1, 0, 1]); // memory: 1 page
        m.extend([7, 5, 1, 1, b'f', 0, 0]); // export "f": func 0
        m.extend([10, 6, 1, 4, 0, 0x41, n, 0x0b]); // code: i32.const n
        m
    }

    fn instantiate(bytes: &[u8]) -> i32 {
        wr_buffer(bytes.len() as u32);
        with(|s| s.buffer.copy_from_slice(bytes));
        wr_instantiate(bytes.len() as u32, 0)
    }

    fn call_f(h: i32) -> Option<u64> {
        wr_buffer(1);
        with(|s| s.buffer[0] = b'f');
        (wr_call(h, 1, 0) == 1).then(|| with(|s| u64::from_le_bytes(s.buffer[..8].try_into().unwrap())))
    }

    /// Review 5.1.0, H4: a handle from before `wr_reset` named the new instance at its index and ran it.
    #[test]
    fn a_handle_from_before_a_reset_names_no_instance() {
        let a = instantiate(&returning(7));
        assert!(a > 0, "{}", with(|s| s.error.clone()));
        assert_eq!(call_f(a), Some(7), "{}", with(|s| s.error.clone()));
        wr_reset();
        let b = instantiate(&returning(9));
        assert_ne!(a, b);
        assert_eq!(call_f(b), Some(9));
        assert_eq!(call_f(a), None, "the stale handle ran an instance");
        assert_eq!(with(|s| s.error.clone()), format!("no instance {a}"));
    }

    /// Re-review 5.1.0, N1: `wr_drop` missed the handles retired by a reset, so after one it dropped the
    /// instance next to the one named (and a stale handle dropped a new instance).
    #[test]
    fn a_drop_after_a_reset_forgets_only_the_handle_named() {
        let a = instantiate(&returning(1));
        wr_reset();
        let (b, c) = (instantiate(&returning(2)), instantiate(&returning(3)));
        wr_drop(a);
        assert_eq!((call_f(b), call_f(c)), (Some(2), Some(3)), "a stale drop hit a live instance");
        wr_drop(b);
        assert_eq!(call_f(b), None);
        assert_eq!(call_f(c), Some(3), "the drop hit the instance next to the one named");
    }

    /// Review 5.1.0, H2: a read sized the buffer to `len` before checking the range, so a huge `len` made the
    /// runner allocate it (on wasm32, past what it could get: an abort).
    #[test]
    fn a_read_past_guest_memory_is_refused_before_any_allocation() {
        let h = instantiate(&returning(1));
        wr_buffer(0);
        assert_eq!(wr_memory_read(h, 0, 1 << 24), -1);
        assert_eq!(with(|s| s.error.clone()), "out of bounds");
        assert!(with(|s| s.buffer.capacity()) < 1 << 24, "the buffer was sized to the refused length");
        assert_eq!(wr_memory_read(h, 65_532, 4), 0);
        assert_eq!(with(|s| s.buffer.len()), 4);
    }

    fn fs_put(path: &str, data: &[u8]) -> i32 {
        let mut b = path.as_bytes().to_vec();
        b.extend_from_slice(data);
        wr_buffer(b.len() as u32);
        with(|s| s.buffer.copy_from_slice(&b));
        wr_fs_put(path.len() as u32, data.len() as u32)
    }

    fn fs_get(path: &str) -> Option<Vec<u8>> {
        wr_buffer(path.len() as u32);
        with(|s| s.buffer.copy_from_slice(path.as_bytes()));
        (wr_fs_get(path.len() as u32) == 0).then(|| with(|s| s.buffer.clone()))
    }

    /// W19 step 3, phase 1: the host puts a file in the runner's tree, a WASI guest reads it from `/` and writes
    /// another, and the host reads that back and sees it listed; a second guest sees the first one's file (D2).
    #[test]
    fn a_guest_reads_and_writes_the_runners_files() {
        assert_eq!(fs_put("in/data.txt", b"abc"), 0, "{}", with(|s| s.error.clone()));
        // fd 3 is `/`: open in/data.txt, read 3 bytes to 100, create out.txt, write them doubled.
        let guest = wasmrt_core::wat::assemble(
            br#"(module
              (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
              (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
              (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "in/data.txt")
              (data (i32.const 16) "out.txt")
              (func (export "go") (result i32)
                (drop (call $open (i32.const 3) (i32.const 0) (i32.const 0) (i32.const 11) (i32.const 0)
                  (i64.const -1) (i64.const -1) (i32.const 0) (i32.const 32)))
                (i32.store (i32.const 40) (i32.const 100)) (i32.store (i32.const 44) (i32.const 3))
                (drop (call $read (i32.load (i32.const 32)) (i32.const 40) (i32.const 1) (i32.const 48)))
                (drop (call $open (i32.const 3) (i32.const 0) (i32.const 16) (i32.const 7) (i32.const 1)
                  (i64.const -1) (i64.const -1) (i32.const 0) (i32.const 36)))
                (i32.store (i32.const 52) (i32.const 100)) (i32.store (i32.const 56) (i32.const 3))
                (i32.store (i32.const 60) (i32.const 100)) (i32.store (i32.const 64) (i32.const 3))
                (call $write (i32.load (i32.const 36)) (i32.const 52) (i32.const 2) (i32.const 48))))"#,
        )
        .expect("assemble");
        wr_buffer(guest.len() as u32);
        with(|s| s.buffer.copy_from_slice(&guest));
        let h = wr_instantiate(guest.len() as u32, 1);
        assert!(h > 0, "{}", with(|s| s.error.clone()));
        wr_buffer(2);
        with(|s| s.buffer.copy_from_slice(b"go"));
        assert_eq!(wr_call(h, 2, 0), 1, "{}", with(|s| s.error.clone()));
        assert_eq!(with(|s| s.buffer[..8].to_vec()), 0u64.to_le_bytes(), "the write's errno");
        assert_eq!(fs_get("out.txt").as_deref(), Some(&b"abcabc"[..]));
        assert_eq!(fs_get("/in/data.txt").as_deref(), Some(&b"abc"[..]), "a leading / is the root too");
        assert_eq!(fs_get("missing"), None);
        assert_eq!(with(|s| s.error.clone()), "cannot read `missing`: no such file or directory (errno 44)");

        assert_eq!(wr_fs_list(), 3);
        let listing = with(|s| s.buffer.clone());
        let mut at = 0;
        let mut got = Vec::new();
        while at < listing.len() {
            let dir = listing[at] == 1;
            let size = u64::from_le_bytes(listing[at + 1..at + 9].try_into().unwrap());
            let n = u32::from_le_bytes(listing[at + 9..at + 13].try_into().unwrap()) as usize;
            got.push((String::from_utf8(listing[at + 13..at + 13 + n].to_vec()).unwrap(), dir, size));
            at += 13 + n;
        }
        assert_eq!(got, [("in".into(), true, 0), ("in/data.txt".into(), false, 3), ("out.txt".into(), false, 6)]);

        // Another guest, after a reset of the store, still sees the files: the tree is the runner's.
        wr_reset();
        assert_eq!(fs_put("out.txt", b"XXXXXXXXXX"), 0);
        let h = wr_instantiate_bytes(&guest);
        wr_buffer(2);
        with(|s| s.buffer.copy_from_slice(b"go"));
        assert_eq!(wr_call(h, 2, 0), 1);
        // Opened without TRUNC or APPEND, the write starts at 0 and overwrites, as POSIX: the rest stays.
        assert_eq!(fs_get("out.txt").as_deref(), Some(&b"abcabcXXXX"[..]));

        wr_buffer(2);
        with(|s| s.buffer.copy_from_slice(b"in"));
        assert_eq!(wr_fs_remove(2), 0);
        assert_eq!(fs_get("in/data.txt"), None);
        assert_eq!(fs_put("../x", b""), -1, "a host path cannot climb out of the tree");
    }

    fn wr_instantiate_bytes(bytes: &[u8]) -> i32 {
        wr_buffer(bytes.len() as u32);
        with(|s| s.buffer.copy_from_slice(bytes));
        wr_instantiate(bytes.len() as u32, 1)
    }

    /// Review 5.1.0, H3: `name_len + nargs * 8` wrapped on wasm32 and passed the length check. On a 64-bit host
    /// it cannot wrap, so this pins the refusal; the wasm32 case was checked by running the runner.
    #[test]
    fn a_call_longer_than_the_buffer_is_refused() {
        let h = instantiate(&returning(1));
        wr_buffer(16);
        assert_eq!(wr_call(h, u32::MAX, u32::MAX), -1);
        assert_eq!(wr_call(h, 0, 0x2000_0000), -1);
        assert_eq!(with(|s| s.error.clone()), "the buffer is shorter than the call");
    }
}
