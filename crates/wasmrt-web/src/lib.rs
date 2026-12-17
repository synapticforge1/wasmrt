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
//! **The guest's WASI** goes through `wasmrt-core`'s WASI, which on `wasm32-wasip1` calls the host's
//! `wasi_snapshot_preview1` imports through Rust's `std`. A backend that calls JS directly is W19 step 3.
//!
//! | export | what it does |
//! | --- | --- |
//! | `wr_buffer(len) -> ptr` | the exchange buffer, `len` bytes, zeroed |
//! | `wr_buffer_at() -> u64` | the buffer's address (low 32 bits) and length (high 32), after a call refilled it |
//! | `wr_set_args(len)` | the next WASI instance's argv: the buffer's first `len` bytes, NUL-separated |
//! | `wr_instantiate(len, wasi) -> handle` | instantiate the module in the buffer's first `len` bytes; `wasi` 1 links WASI; < 0 on error |
//! | `wr_call(handle, name_len, nargs) -> n` | call the export named by the buffer's first `name_len` bytes with `nargs` 8-byte arguments after it; results (8 bytes each) go to the buffer's start; < 0 on a trap |
//! | `wr_exit_code(handle) -> code` | a WASI guest's `proc_exit` status, or -1 when it has none |
//! | `wr_memory_size(handle) -> bytes` | the guest's memory 0 |
//! | `wr_memory_read(handle, offset, len) -> ok` / `wr_memory_write(...)` | copy between the guest's memory and the buffer |
//! | `wr_drop(handle)` | free an instance |
//! | `wr_error() -> len` | the last error's message, written to the buffer |
#![deny(unsafe_code)]

use std::cell::RefCell;

use wasmrt_core::features::Features;
use wasmrt_core::interp::{self, Imports, InstanceId, Store, Value};
use wasmrt_core::module::{self, Extern};
use wasmrt_core::types::ValType;
use wasmrt_core::wasi::{self, SharedCtx, WasiCtx};

struct Slot {
    store: Store,
    id: InstanceId,
    wasi: Option<SharedCtx>,
    funcs: Vec<(String, u32, Vec<ValType>, Vec<ValType>)>,
}

#[derive(Default)]
struct State {
    buffer: Vec<u8>,
    args: Vec<Vec<u8>>,
    slots: Vec<Option<Slot>>,
    error: String,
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

/// Instantiate the module in the buffer's first `len` bytes. `wasi` 1 links WASI preview 1.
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
        let (imports, ctx) = if wasi_on == 0 {
            (Imports::new(), None)
        } else {
            let Some(ctx) = WasiCtx::new() else {
                return fail(s, "no entropy for the guest's RNG".into());
            };
            let shared = wasi::shared(ctx.with_args(core::mem::take(&mut s.args)));
            match wasi::link(&md, &shared) {
                Ok(i) => (i, Some(shared)),
                Err(e) => return fail(s, format!("cannot link WASI: {e}")),
            }
        };
        let mut store = Store::with_limits(interp::ResourceLimits::default());
        match store.instantiate(md, imports) {
            Ok(id) => {
                s.slots.push(Some(Slot { store, id, wasi: ctx, funcs }));
                i32::try_from(s.slots.len()).unwrap_or(-1)
            }
            Err(e) => fail(s, format!("instantiation failed: {e}")),
        }
    })
}

fn slot(s: &mut State, handle: i32) -> Option<&mut Slot> {
    let i = usize::try_from(handle).ok()?.checked_sub(1)?;
    s.slots.get_mut(i)?.as_mut()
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
        if s.buffer.len() < name_len + nargs * 8 {
            return fail(s, "the buffer is shorter than the call".into());
        }
        let name = String::from_utf8_lossy(&s.buffer[..name_len]).into_owned();
        let raw: Vec<u64> = (0..nargs)
            .map(|i| {
                let at = name_len + i * 8;
                u64::from_le_bytes(s.buffer[at..at + 8].try_into().unwrap_or([0; 8]))
            })
            .collect();
        let Some(sl) = slot(s, handle) else { return fail(s, format!("no instance {handle}")) };
        let Some((_, index, params, _)) = sl.funcs.iter().find(|f| f.0 == name).cloned() else {
            return fail(s, format!("no exported function `{name}`"));
        };
        if params.len() != nargs {
            return fail(s, format!("`{name}` takes {} argument(s), got {nargs}", params.len()));
        }
        let args: Vec<Value> = raw.iter().zip(&params).map(|(&r, &t)| to_value(r, t)).collect();
        match sl.store.invoke_index(sl.id, index, &args) {
            Ok(results) => {
                let n = results.len();
                s.buffer.clear();
                for v in results {
                    s.buffer.extend_from_slice(&(v as u64).to_le_bytes());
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
    with(|s| {
        slot(s, handle).and_then(|sl| sl.wasi.as_ref()?.borrow().exit_code()).unwrap_or(-1)
    })
}

/// The guest's memory 0, in bytes (0 when it has none).
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_memory_size(handle: i32) -> u32 {
    with(|s| {
        slot(s, handle).and_then(|sl| sl.store.memory(sl.id, 0)).map(|m| m.bytes.len()).map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX))
    })
}

fn copy(handle: i32, offset: u32, len: u32, to_guest: bool) -> i32 {
    with(|s| {
        let (offset, len) = (offset as usize, len as usize);
        if !to_guest {
            s.buffer.clear();
            s.buffer.resize(len, 0);
        } else if s.buffer.len() < len {
            return fail(s, "the buffer is shorter than the write".into());
        }
        let State { buffer, slots, .. } = s;
        let Some(sl) = usize::try_from(handle).ok().and_then(|h| h.checked_sub(1)).and_then(|i| slots.get_mut(i)?.as_mut()) else {
            return fail(s, format!("no instance {handle}"));
        };
        let range = offset.checked_add(len).map(|end| offset..end);
        let bytes = sl.store.memory_mut(sl.id, 0).and_then(|m| m.bytes.get_mut(range?));
        let ok = match bytes {
            Some(b) if to_guest => {
                b.copy_from_slice(&buffer[..len]);
                true
            }
            Some(b) => {
                buffer[..len].copy_from_slice(b);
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

/// Free an instance.
#[allow(unsafe_code)] // only the export name: the host binds it
#[unsafe(no_mangle)]
pub extern "C" fn wr_drop(handle: i32) {
    with(|s| {
        if let Some(i) = usize::try_from(handle).ok().and_then(|h| h.checked_sub(1))
            && let Some(slot) = s.slots.get_mut(i)
        {
            *slot = None;
        }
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
