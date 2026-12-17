// SPDX-License-Identifier: MIT OR Apache-2.0
//! Letter C66, H4 (rsxtk): `fd_write` / `fd_pwrite` to a FILE gathered every iovec into one host buffer before
//! writing, outside every budget. A one-page guest passing N iovecs over the same 64 KiB made the host allocate
//! N × 64 KiB: 100,000 iovecs of 1 MiB asked for 100 GiB and aborted the process. It now writes from guest memory
//! one iovec at a time, as stdout and stderr already did.
//!
//! The test counts the host's heap: this file is its own test binary, with one test, so its counting
//! allocator sees nothing else. `unsafe` is the `GlobalAlloc` contract, test-only: `wasmrt-core` itself
//! stays `forbid(unsafe_code)`, and an integration test is a separate crate.
#![cfg(feature = "std")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call is forwarded unchanged to `System`; only the byte counts are kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = LIVE.fetch_add(l.size(), Ordering::Relaxed) + l.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static A: Counting = Counting;

/// 256 iovecs, each the guest's whole 64 KiB page: 16 MiB written from 64 KiB of guest memory. On 5.1.1 the
/// host gathered all 16 MiB first; now what the call allocates is the iovec list (2 KiB), not the bytes.
#[test]
fn a_file_write_streams_its_iovecs_instead_of_gathering_them() {
    use wasmrt_core::interp::{as_i32, Instance};
    use wasmrt_core::wasi::{fs::rights, link, shared, WasiCtx};

    let dir = std::env::temp_dir().join(format!("wasmrt-c66-h4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = r#"(module
      (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
      (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (data (i32.const 4000) "out.bin")
      (func (export "_start") (result i32) (local $e i32) (local $i i32)
        ;; O_CREAT | O_TRUNC
        (local.set $e (call $open (i32.const 3) (i32.const 0) (i32.const 4000) (i32.const 7) (i32.const 9)
          (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 4100)))
        (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
        ;; iovecs at 0..2048: each one is (0, 65536)
        (loop $l
          (i32.store (i32.mul (local.get $i) (i32.const 8)) (i32.const 0))
          (i32.store (i32.add (i32.mul (local.get $i) (i32.const 8)) (i32.const 4)) (i32.const 65536))
          (local.set $i (i32.add (local.get $i) (i32.const 1)))
          (br_if $l (i32.lt_u (local.get $i) (i32.const 256))))
        (local.set $e (call $write (i32.load (i32.const 4100)) (i32.const 0) (i32.const 256) (i32.const 4104)))
        (if (local.get $e) (then (return (i32.sub (i32.const -1000) (local.get $e)))))
        (i32.load (i32.const 4104))))"#;
    let bytes = wasmrt_core::wat::assemble(src.as_bytes()).expect("assemble");
    let md = wasmrt_core::module::decode(&bytes).expect("decode");
    let ctx = WasiCtx::deterministic([0; 32]).with_preopen(&dir, "/out", rights::READ_WRITE).expect("preopen");
    let sh = shared(ctx);
    let imports = link(&md, &sh).expect("link");
    let mut inst = Instance::new_with_imports(md, imports).expect("instantiate");

    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let r = inst.invoke("_start", &[]).expect("_start trapped");
    let grew = PEAK.load(Ordering::Relaxed) - before;

    let written = std::fs::metadata(dir.join("out.bin")).map(|m| m.len());
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(as_i32(r[0]), 16 << 20, "the count written (negative: an errno)");
    assert_eq!(written.unwrap(), 16 << 20, "the file holds every iovec");
    assert!(grew < 1 << 20, "the call allocated {grew} bytes: it gathered the iovecs (16 MiB) before writing");
}
