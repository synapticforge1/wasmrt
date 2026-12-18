// SPDX-License-Identifier: MIT OR Apache-2.0
//! Letter C71, H5 (rsxtk, on 5.1.2): a RUNNING frame's operand stack grew by `Vec::push`, which aborts the process
//! when the host cannot give the memory, within any `--max-memory`. It now grows only at the run loop's head, by a
//! fallible reservation, and a host that refuses fails the call with "call stack exhausted".
//!
//! The test needs a host that says no, so this file is its own test binary with an allocator that, once armed,
//! refuses every allocation over 4 KiB. `unsafe` is the `GlobalAlloc` contract, test-only: `wasmrt-core` itself
//! stays `forbid(unsafe_code)`, and an integration test is a separate crate. On 5.1.2 the armed call aborts the
//! test process ("memory allocation of 8192 bytes failed").
#![cfg(feature = "std")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, Ordering};

struct Refusing;
static ARMED: AtomicBool = AtomicBool::new(false);
const REFUSE_OVER: usize = 4096;

// SAFETY: forwarded unchanged to `System`, except that an armed request over the limit gets null, which the
// `GlobalAlloc` contract allows (an allocation failure).
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if ARMED.load(Ordering::Relaxed) && l.size() > REFUSE_OVER {
            return std::ptr::null_mut();
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new_size: usize) -> *mut u8 {
        if ARMED.load(Ordering::Relaxed) && new_size > REFUSE_OVER {
            return std::ptr::null_mut();
        }
        unsafe { System.realloc(p, l, new_size) }
    }
}

#[global_allocator]
static A: Refusing = Refusing;

/// rsxtk's `ops.wat` shape, larger: each call pushes 600 values, then calls itself. A frame needs about 600 slots,
/// 4.8 KiB even at 8 bytes a slot (a body of numbers only, W20 option B; rsxtk's 300 fit in 4 KiB there), which the
/// armed host refuses.
#[test]
fn an_operand_stack_the_host_cannot_grow_is_call_stack_exhausted() {
    use wasmrt_core::interp::{i32_value, Instance, Trap};

    let n = 600;
    let mut src = String::from("(module (func $f (export \"f\") (param $n i32) (result i32)\n");
    for i in 0..n {
        src.push_str(&format!("i64.const {i}\n"));
    }
    src.push_str(
        "(if (result i32) (i32.eqz (local.get $n)) (then (i32.const 0))\n\
         (else (call $f (i32.sub (local.get $n) (i32.const 1)))))\n(local.set $n)\n",
    );
    for _ in 0..n {
        src.push_str("drop\n");
    }
    src.push_str("(local.get $n)))");
    let bytes = wasmrt_core::wat::assemble(src.as_bytes()).expect("assemble");
    let md = wasmrt_core::module::decode(&bytes).expect("decode");
    let mut inst = Instance::new(md).expect("instantiate");

    // Unarmed: decodes the body (its first call) and runs one frame, which grows its frame to about 600 slots.
    inst.invoke("f", &[i32_value(0)]).expect("the unarmed call");

    // Armed: the first frame reuses that stack; the second starts small and must grow past 4 KiB.
    ARMED.store(true, Ordering::Relaxed);
    let r = inst.invoke("f", &[i32_value(1)]);
    ARMED.store(false, Ordering::Relaxed);
    match r {
        Err(Trap::CallStackExhausted) => {}
        other => panic!("expected CallStackExhausted, got {other:?}"),
    }

    // The instance is still usable once the host has memory again.
    inst.invoke("f", &[i32_value(1)]).expect("after the refusal");
}
