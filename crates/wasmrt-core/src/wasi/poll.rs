// SPDX-License-Identifier: MIT OR Apache-2.0
//! WASI preview-1 **clocks and `poll_oneoff`** (W18), and preview 0's subscription layout.
//!
//! The answers follow wasmtime 51 where it gives one, measured on win-x64 on 2026-12-17:
//! - `clock_time_get` / `clock_res_get`: realtime (0) and monotonic (1); the two CPU-time clocks (2, 3) are
//!   BADF, as wasmtime answers them (std has no process CPU clock). An id past 3 is INVAL (wasmtime traps:
//!   an invalid enum value).
//! - `poll_oneoff`: no subscription is INVAL. A subscription on an fd that is not open, or one asking to read
//!   a stream that only writes (or the reverse), fails the WHOLE call with BADF, as wasmtime does, rather than
//!   one event. A clock on a CPU-time id waits as a monotonic one would (wasmtime: the same). Everything
//!   ready at the moment of the call is reported together; with nothing ready, the call sleeps until the first
//!   clock is due, waking every millisecond while a socket it watches has nothing yet.
//! - A regular file is always ready: to read, with the bytes left past its position; to write, at once. A
//!   standard output stream is always ready to write. Stdin is ready to read: with the embedder's bytes, with
//!   how many are left; with the process's stdin ([`super::WasiCtx::inherit_stdin`]), at once, because std
//!   cannot ask whether a read would wait, so the read that follows waits instead.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::fs::FdEntry;
use super::{errno as err, SharedCtx, MEM};
use crate::interp::{Caller, Trap, Value};

const REALTIME: u32 = 0;
const MONOTONIC: u32 = 1;
const PROCESS_CPUTIME: u32 = 2;
const THREAD_CPUTIME: u32 = 3;

/// The monotonic clock's zero: the first time any guest asked. Only differences of it mean anything.
fn anchor() -> Instant {
    static ANCHOR: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *ANCHOR.get_or_init(Instant::now)
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// `clock_time_get`'s value for a clock id, or its errno.
pub(crate) fn clock_now(id: u32) -> Result<u64, i32> {
    match id {
        REALTIME => Ok(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, nanos)),
        // One added, so the first reading is not 0, which some guests read as "no clock".
        MONOTONIC => Ok(nanos(anchor().elapsed()).saturating_add(1)),
        PROCESS_CPUTIME | THREAD_CPUTIME => Err(err::BADF),
        _ => Err(err::INVAL),
    }
}

/// `clock_res_get`'s value: what a reading can be trusted to, 1 µs, as before W18.
pub(crate) fn clock_res(id: u32) -> Result<u64, i32> {
    clock_now(id).map(|_| 1_000)
}

/// The two subscription layouts: preview 1's 48 bytes, and preview 0's 56, whose clock carries an extra
/// `identifier` (u64) before the clock id.
#[derive(Clone, Copy)]
pub(crate) enum Layout {
    P1,
    P0,
}

impl Layout {
    fn size(self) -> u32 {
        match self {
            Layout::P1 => 48,
            Layout::P0 => 56,
        }
    }
    /// The offset of the clock id within a subscription; the timeout follows at +8, its flags at +24.
    fn clock_at(self) -> usize {
        match self {
            Layout::P1 => 16,
            Layout::P0 => 24,
        }
    }
}

const EVENT_LEN: u32 = 32;
const EVENTTYPE_CLOCK: u8 = 0;
const EVENTTYPE_FD_READ: u8 = 1;
const EVENTTYPE_FD_WRITE: u8 = 2;
const SUBCLOCKFLAGS_ABSTIME: u16 = 1;
const EVENTRWFLAGS_HANGUP: u16 = 1;

fn le_u64(b: &[u8], at: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(a)
}

fn le_u32(b: &[u8], at: usize) -> u32 {
    let mut a = [0u8; 4];
    a.copy_from_slice(&b[at..at + 4]);
    u32::from_le_bytes(a)
}

/// One subscription's state at a moment: due (with the event's error, `nbytes` and flags), waiting for a
/// time, or waiting on a socket.
enum Readiness {
    Due { error: u16, nbytes: u64, flags: u16 },
    In(Duration),
    Socket,
}

/// How far a clock subscription is from due, measured from the call's `start`.
fn clock_wait(id: u32, timeout: u64, flags: u16, start: Instant) -> Result<Duration, i32> {
    if id > THREAD_CPUTIME {
        return Err(err::INVAL);
    }
    if flags & SUBCLOCKFLAGS_ABSTIME == 0 {
        return Ok(Duration::from_nanos(timeout).saturating_sub(start.elapsed()));
    }
    let now = if id == REALTIME { clock_now(REALTIME)? } else { nanos(anchor().elapsed()).saturating_add(1) };
    Ok(Duration::from_nanos(timeout.saturating_sub(now)))
}

/// An fd subscription's readiness, or the errno that fails the whole call.
fn fd_ready(ctx: &SharedCtx, fd: i32, write: bool) -> Result<Readiness, i32> {
    let mut ctx = ctx.borrow_mut();
    let ctx = &mut *ctx;
    if let Some(s) = ctx.fds.sock(fd) {
        if write {
            return Ok(Readiness::Due { error: 0, nbytes: 0, flags: 0 });
        }
        return Ok(match s.read_ready() {
            None => Readiness::Socket,
            Some(Ok((n, hangup))) => {
                Readiness::Due { error: 0, nbytes: n, flags: if hangup { EVENTRWFLAGS_HANGUP } else { 0 } }
            }
            Some(Err(e)) => Readiness::Due { error: e as u16, nbytes: 0, flags: 0 },
        });
    }
    // A virtual file (W19 step 3) is always ready, with what is left after its cursor; a virtual directory is
    // BADF, as a host directory is below.
    if let Some(v) = ctx.fds.virt(fd) {
        return match v.filetype() {
            super::fs::filetype::REGULAR_FILE => {
                Ok(Readiness::Due { error: 0, nbytes: if write { 0 } else { v.readable() }, flags: 0 })
            }
            _ => Err(err::BADF),
        };
    }
    match ctx.fds.get(fd) {
        Some(FdEntry::File(f)) => {
            let nbytes = if write {
                0
            } else {
                use std::io::Seek;
                let len = f.file.metadata().map_or(0, |m| m.len());
                let pos = (&f.file).stream_position().unwrap_or(len);
                len.saturating_sub(pos)
            };
            Ok(Readiness::Due { error: 0, nbytes, flags: 0 })
        }
        Some(FdEntry::Stdin) if !write => {
            let nbytes = if ctx.stdin_inherit { 0 } else { (ctx.stdin.len() - ctx.stdin_pos.min(ctx.stdin.len())) as u64 };
            Ok(Readiness::Due { error: 0, nbytes, flags: 0 })
        }
        Some(FdEntry::Stdout | FdEntry::Stderr) if write => Ok(Readiness::Due { error: 0, nbytes: 0, flags: 0 }),
        _ => Err(err::BADF),
    }
}

/// `poll_oneoff(in, out, nsubscriptions, nevents)`.
pub(crate) fn poll_oneoff(
    ctx: &SharedCtx,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    layout: Layout,
) -> Result<(), Trap> {
    let ret = |results: &mut [Value], code| super::errno(results, code);
    let (input, output, n, nevents) =
        (super::arg(args, 0) as u32, super::arg(args, 1) as u32, super::arg(args, 2) as u32, super::arg(args, 3) as u32);
    if n == 0 {
        return ret(results, err::INVAL);
    }
    // Every subscription, every event slot and the count are checked before anything waits or is written.
    let in_len = u64::from(n) * u64::from(layout.size());
    let out_len = u64::from(n) * u64::from(EVENT_LEN);
    let fits = |c: &Caller<'_>, at: u32, len: u64| usize::try_from(len).ok().and_then(|l| c.read(MEM, u64::from(at), l)).is_some();
    if !fits(c, input, in_len) || !fits(c, output, out_len) || !super::slot_ok(c, nevents, 4) {
        return ret(results, err::FAULT);
    }
    let start = Instant::now();
    loop {
        // One pass: write every due event, note the soonest clock and whether a socket is pending. The
        // subscriptions are read from guest memory each pass rather than copied, so their count sizes nothing.
        let mut due: u32 = 0;
        let mut soonest: Option<Duration> = None;
        let mut socket_pending = false;
        for i in 0..n {
            let at = u64::from(input) + u64::from(i) * u64::from(layout.size());
            let Some(sub) = c.read(MEM, at, layout.size() as usize) else {
                return ret(results, err::FAULT); // checked above
            };
            let (userdata, tag) = (le_u64(sub, 0), sub[8]);
            let state = match tag {
                EVENTTYPE_CLOCK => {
                    let k = layout.clock_at();
                    let (id, timeout) = (le_u32(sub, k), le_u64(sub, k + 8));
                    let flags = u16::from_le_bytes([sub[k + 24], sub[k + 25]]);
                    match clock_wait(id, timeout, flags, start) {
                        Ok(d) if d.is_zero() => Readiness::Due { error: 0, nbytes: 0, flags: 0 },
                        Ok(d) => Readiness::In(d),
                        Err(e) => return ret(results, e),
                    }
                }
                EVENTTYPE_FD_READ | EVENTTYPE_FD_WRITE => {
                    let fd = le_u32(sub, 16) as i32;
                    match fd_ready(ctx, fd, tag == EVENTTYPE_FD_WRITE) {
                        Ok(r) => r,
                        Err(e) => return ret(results, e),
                    }
                }
                _ => return ret(results, err::INVAL),
            };
            match state {
                Readiness::Due { error, nbytes, flags } => {
                    let at = u64::from(output) + u64::from(due) * u64::from(EVENT_LEN);
                    let Some(ev) = c.write(MEM, at, EVENT_LEN as usize) else {
                        return ret(results, err::FAULT); // checked above
                    };
                    ev.fill(0);
                    ev[0..8].copy_from_slice(&userdata.to_le_bytes());
                    ev[8..10].copy_from_slice(&error.to_le_bytes());
                    ev[10] = tag;
                    if tag != EVENTTYPE_CLOCK {
                        ev[16..24].copy_from_slice(&nbytes.to_le_bytes());
                        ev[24..26].copy_from_slice(&flags.to_le_bytes());
                    }
                    due += 1;
                }
                Readiness::In(d) => soonest = Some(soonest.map_or(d, |s| s.min(d))),
                Readiness::Socket => socket_pending = true,
            }
        }
        if due > 0 {
            let _ = super::write_u32(c, nevents, due); // checked above
            return ret(results, err::SUCCESS);
        }
        // Nothing due: wait for the soonest clock, in 1 ms steps while a socket may become ready first.
        let step = if socket_pending { Duration::from_millis(1) } else { Duration::MAX };
        std::thread::sleep(soonest.unwrap_or(step).min(step));
    }
}

/// A preview-0 guest's `filestat` is 56 bytes, not 64: `nlink` is a u32 at 20, and the fields after it move up
/// by 8 (W18). Re-laid in place from the preview-1 form the filesystem layer writes into a host buffer.
pub(crate) fn p1_filestat_to_p0(p1: &[u8; 64]) -> [u8; 56] {
    let mut p0 = [0u8; 56];
    p0[0..17].copy_from_slice(&p1[0..17]); // dev, ino, filetype
    let nlink = u32::try_from(le_u64(p1, 24)).unwrap_or(u32::MAX);
    p0[20..24].copy_from_slice(&nlink.to_le_bytes());
    p0[24..56].copy_from_slice(&p1[32..64]); // size, atim, mtim, ctim
    p0
}
