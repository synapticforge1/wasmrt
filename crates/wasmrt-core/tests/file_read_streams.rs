// SPDX-License-Identifier: MIT OR Apache-2.0
//! Review of 5.1.2, B-F1 (H4's read-side twin, letter C66): `fd_read` / `fd_pread` on a FILE gave every iovec its
//! own host buffer and kept them all until the end of the call, so N iovecs over the same guest buffer held N
//! times it. A run of small iovecs now shares one bounded buffer, and a large one is read straight into guest
//! memory.
//!
//! As in `file_write_streams.rs`: this file is its own test binary with one test, so its counting allocator sees
//! nothing else. `unsafe` is the `GlobalAlloc` contract, test-only; `wasmrt-core` stays `forbid(unsafe_code)`.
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

/// A 16 MiB file read by one `fd_read` into 4,096 iovecs of 4 KiB over the same guest page, then by another into
/// 256 iovecs of the guest's whole 64 KiB page: both take every byte, and neither makes the host hold them. On
/// 5.1.1 the first call held 16 MiB of per-iovec buffers, and the second 16 MiB more.
#[test]
fn a_file_read_streams_its_iovecs_instead_of_gathering_them() {
    use wasmrt_core::interp::{as_i32, Instance};
    use wasmrt_core::wasi::{fs::rights, link, shared, WasiCtx};

    let dir = std::env::temp_dir().join(format!("wasmrt-review-bf1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("in.bin"), vec![7u8; 32 << 20]).unwrap();
    let src = r#"(module
      (import "wasi_snapshot_preview1" "path_open" (func $open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
      (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 2)
      (data (i32.const 65536) "in.bin")
      (func $iovs (param $n i32) (param $len i32) (local $i i32)
        (local.set $i (i32.const 0))
        (loop $l
          (i32.store (i32.add (i32.const 70000) (i32.mul (local.get $i) (i32.const 8))) (i32.const 0))
          (i32.store (i32.add (i32.const 70004) (i32.mul (local.get $i) (i32.const 8))) (local.get $len))
          (local.set $i (i32.add (local.get $i) (i32.const 1)))
          (br_if $l (i32.lt_u (local.get $i) (local.get $n)))))
      (func (export "_start") (result i32) (local $e i32) (local $a i32)
        (local.set $e (call $open (i32.const 3) (i32.const 0) (i32.const 65536) (i32.const 6) (i32.const 0)
          (i64.const 0x1FFFFFFF) (i64.const 0x1FFFFFFF) (i32.const 0) (i32.const 65600)))
        (if (local.get $e) (then (return (i32.sub (i32.const 0) (local.get $e)))))
        ;; 4,096 iovecs of 4 KiB
        (call $iovs (i32.const 4096) (i32.const 4096))
        (local.set $e (call $read (i32.load (i32.const 65600)) (i32.const 70000) (i32.const 4096) (i32.const 65604)))
        (if (local.get $e) (then (return (i32.sub (i32.const -1000) (local.get $e)))))
        (local.set $a (i32.load (i32.const 65604)))
        ;; 256 iovecs of 64 KiB
        (call $iovs (i32.const 256) (i32.const 65536))
        (local.set $e (call $read (i32.load (i32.const 65600)) (i32.const 70000) (i32.const 256) (i32.const 65604)))
        (if (local.get $e) (then (return (i32.sub (i32.const -2000) (local.get $e)))))
        ;; both counts must be 16 MiB, and the guest's page holds file bytes
        (if (i32.ne (local.get $a) (i32.const 16777216)) (then (return (i32.const -3))))
        (if (i32.ne (i32.load8_u (i32.const 4095)) (i32.const 7)) (then (return (i32.const -4))))
        (i32.load (i32.const 65604))))"#;
    let bytes = wasmrt_core::wat::assemble(src.as_bytes()).expect("assemble");
    let md = wasmrt_core::module::decode(&bytes).expect("decode");
    let ctx = WasiCtx::deterministic([0; 32]).with_preopen(&dir, "/in", rights::READ_ONLY).expect("preopen");
    let sh = shared(ctx);
    let imports = link(&md, &sh).expect("link");
    let mut inst = Instance::new_with_imports(md, imports).expect("instantiate");

    let before = LIVE.load(Ordering::Relaxed);
    PEAK.store(before, Ordering::Relaxed);
    let r = inst.invoke("_start", &[]).expect("_start trapped");
    let grew = PEAK.load(Ordering::Relaxed) - before;

    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(as_i32(r[0]), 16 << 20, "negative: an errno (-1000 / -2000 - e) or a wrong count (-3) or byte (-4)");
    assert!(grew < 1 << 20, "the reads allocated {grew} bytes: they gathered the iovecs before copying");
}
