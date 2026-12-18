// SPDX-License-Identifier: MIT OR Apache-2.0
//! A WASI **preview 0** guest made by a real toolchain (W18's gap): rustc compiles it for `wasm32-unknown-unknown`,
//! and every import comes from `wasi_unstable` with preview 0's own layouts, as the `wasi` crate's 0.7 releases
//! wrote them. No libc on this machine emits preview 0 any longer, so the declarations are written here.
//!
//! It exercises the three layouts preview 0 does not share with preview 1 (contract `interop-wasi.md` §3.8b), and
//! prints one line per check. A runtime answering with preview 1's layouts prints different numbers.
//!
//! Built (the committed `p0_guest.wasm`), from the repository root:
//!
//! ```text
//! rustc --target wasm32-unknown-unknown --crate-type cdylib --edition 2024 -C opt-level=s -C panic=abort
//!       -C debuginfo=0 -C strip=symbols -o tests/wasi-p0/p0_guest.wasm tests/wasi-p0/p0_guest.rs
//! ```
//!
//! Run with a writable directory preopened as fd 3: `wasmrt wasi --dir <d> p0_guest.wasm`, or
//! `wasmtime run -S preview0 --dir <d>::/ p0_guest.wasm`. Expected output: `crates/wasmrt/tests/cli_wasi_preview0.rs`.
#![no_std]
#![no_main]

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[repr(C)]
struct Ciovec {
    buf: *const u8,
    len: usize,
}

#[repr(C)]
struct Iovec {
    buf: *mut u8,
    len: usize,
}

/// Preview 0's `filestat`: 56 bytes, `nlink` a u32 at 20 (preview 1: a u64 at 24, and 64 bytes).
#[repr(C)]
struct Filestat {
    dev: u64,
    ino: u64,
    filetype: u8,
    nlink: u32,
    size: u64,
    atim: u64,
    mtim: u64,
    ctim: u64,
}

/// Preview 0's clock subscription: 56 bytes, an `identifier` before the clock id (preview 1: 48, no identifier).
#[repr(C)]
struct SubscriptionClock {
    userdata: u64,
    tag: u8,
    identifier: u64,
    clock_id: u32,
    timeout: u64,
    precision: u64,
    flags: u16,
}

/// An event, the same 32 bytes in both previews.
#[repr(C)]
struct Event {
    userdata: u64,
    error: u16,
    kind: u8,
    nbytes: u64,
    flags: u16,
}

const _: () = assert!(size_of::<Filestat>() == 56 && size_of::<SubscriptionClock>() == 56);
const _: () = assert!(size_of::<Event>() == 32);

#[link(wasm_import_module = "wasi_unstable")]
unsafe extern "C" {
    fn fd_write(fd: u32, iovs: *const Ciovec, n: usize, written: *mut usize) -> u16;
    fn fd_read(fd: u32, iovs: *const Iovec, n: usize, read: *mut usize) -> u16;
    fn fd_seek(fd: u32, offset: i64, whence: u8, new: *mut u64) -> u16;
    fn fd_filestat_get(fd: u32, out: *mut Filestat) -> u16;
    fn fd_close(fd: u32) -> u16;
    fn path_open(
        dir: u32,
        dirflags: u32,
        path: *const u8,
        path_len: usize,
        oflags: u16,
        rights: u64,
        inheriting: u64,
        fdflags: u16,
        fd: *mut u32,
    ) -> u16;
    fn path_filestat_get(dir: u32, flags: u32, path: *const u8, path_len: usize, out: *mut Filestat) -> u16;
    fn path_unlink_file(dir: u32, path: *const u8, path_len: usize) -> u16;
    fn poll_oneoff(subs: *const SubscriptionClock, events: *mut Event, n: usize, got: *mut usize) -> u16;
    fn proc_exit(code: u32) -> !;
}

// Preview 0's `whence`: CUR, END, SET (preview 1: SET, CUR, END).
const WHENCE_CUR: u8 = 0;
const WHENCE_END: u8 = 1;
const WHENCE_SET: u8 = 2;
const CLOCK_MONOTONIC: u32 = 1;
const OFLAGS_CREAT_TRUNC: u16 = 1 | 8;
const RIGHTS_ALL: u64 = 0x1FFF_FFFF;

fn out(bytes: &[u8]) {
    let iov = Ciovec { buf: bytes.as_ptr(), len: bytes.len() };
    let mut n = 0;
    // SAFETY: one iovec over a live slice, and a live out-parameter.
    unsafe { fd_write(1, &raw const iov, 1, &raw mut n) };
}

/// Print `label`, then `v` in decimal and a newline.
fn line(label: &[u8], v: u64) {
    let mut d = [0u8; 20];
    let mut i = d.len();
    let mut v = v;
    loop {
        i -= 1;
        d[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out(label);
    out(&d[i..]);
    out(b"\n");
}

/// A failed call ends the run with `100 + errno` after naming the step.
fn ok(step: &[u8], e: u16) {
    if e != 0 {
        line(step, u64::from(e));
        // SAFETY: the import ends the process.
        unsafe { proc_exit(100 + u32::from(e)) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() {
    let name = b"p0.txt";
    let mut fd = 0u32;
    // SAFETY (every call below): pointers to live locals and slices, lengths taken from them.
    ok(b"path_open errno ", unsafe {
        path_open(3, 0, name.as_ptr(), name.len(), OFLAGS_CREAT_TRUNC, RIGHTS_ALL, RIGHTS_ALL, 0, &raw mut fd)
    });
    let text = b"0123456789";
    let iov = Ciovec { buf: text.as_ptr(), len: text.len() };
    let mut n = 0;
    ok(b"fd_write errno ", unsafe { fd_write(fd, &raw const iov, 1, &raw mut n) });

    // whence 2 is SET: offset 3; then CUR +2: 5; then END -1: 9.
    let mut at = 0u64;
    ok(b"seek set errno ", unsafe { fd_seek(fd, 3, WHENCE_SET, &raw mut at) });
    line(b"seek set 3 -> ", at);
    let mut c = [0u8; 1];
    let rd = Iovec { buf: c.as_mut_ptr(), len: 1 };
    ok(b"fd_read errno ", unsafe { fd_read(fd, &raw const rd, 1, &raw mut n) });
    line(b"byte at 3 -> ", u64::from(c[0] - b'0'));
    ok(b"seek cur errno ", unsafe { fd_seek(fd, 2, WHENCE_CUR, &raw mut at) });
    line(b"seek cur +2 -> ", at);
    ok(b"seek end errno ", unsafe { fd_seek(fd, -1, WHENCE_END, &raw mut at) });
    line(b"seek end -1 -> ", at);

    // The 56-byte filestat, with a guard word after it that must stay untouched.
    let mut st = [0u64; 8];
    st[7] = 4242;
    ok(b"fd_filestat_get errno ", unsafe { fd_filestat_get(fd, st.as_mut_ptr().cast()) });
    // SAFETY: the first 56 bytes of `st` are a `Filestat`.
    let fs = unsafe { &*st.as_ptr().cast::<Filestat>() };
    line(b"fd_filestat size -> ", fs.size);
    line(b"fd_filestat nlink -> ", u64::from(fs.nlink));
    line(b"fd_filestat filetype -> ", u64::from(fs.filetype));
    line(b"guard after 56 bytes -> ", st[7]);
    ok(b"fd_close errno ", unsafe { fd_close(fd) });

    let mut ps = Filestat { dev: 0, ino: 0, filetype: 0, nlink: 0, size: 0, atim: 0, mtim: 0, ctim: 0 };
    ok(b"path_filestat_get errno ", unsafe { path_filestat_get(3, 0, name.as_ptr(), name.len(), &raw mut ps) });
    line(b"path_filestat size -> ", ps.size);

    // A relative 1 ms clock subscription: the event carries its userdata back.
    let sub = SubscriptionClock {
        userdata: 99,
        tag: 0,
        identifier: 12345,
        clock_id: CLOCK_MONOTONIC,
        timeout: 1_000_000,
        precision: 0,
        flags: 0,
    };
    let mut ev = Event { userdata: 0, error: 0, kind: 9, nbytes: 0, flags: 0 };
    ok(b"poll_oneoff errno ", unsafe { poll_oneoff(&raw const sub, &raw mut ev, 1, &raw mut n) });
    line(b"poll events -> ", n as u64);
    line(b"poll userdata -> ", ev.userdata);
    line(b"poll error -> ", u64::from(ev.error));
    line(b"poll type -> ", u64::from(ev.kind));

    ok(b"path_unlink_file errno ", unsafe { path_unlink_file(3, name.as_ptr(), name.len()) });
    out(b"preview 0 done\n");
}
