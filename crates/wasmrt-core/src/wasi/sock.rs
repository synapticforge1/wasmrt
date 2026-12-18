// SPDX-License-Identifier: MIT OR Apache-2.0
//! WASI preview-1 **sockets on listeners the host opened** (W18): `sock_accept`, `sock_recv`, `sock_send`,
//! `sock_shutdown`, and `fd_read` / `fd_write` / `fd_fdstat_*` / `poll_oneoff` on a socket fd.
//!
//! Preview 1 has no call that opens a socket: a guest gets one only from a listener its host handed it
//! ([`super::WasiCtx::preopen_listener`], the CLI's `--tcplisten`), as wasmtime's legacy `-S tcplisten` did. The
//! guest can accept on it and talk on what it accepted, and nothing else: it cannot connect out, bind or resolve
//! names. A listener fd comes AFTER the preopened directories, because a libc finds its preopens by asking
//! fd 3, 4, … until one is not a directory.
//!
//! wasmtime 51 dropped the legacy implementation (`tcplisten` is refused, "components do not support"), so these
//! calls have no oracle on this machine; the errno choices follow POSIX and, where wasmtime 51 still answers
//! (`NOTSOCK` for a socket call on a file, `BADF` for no fd), wasmtime.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};

use super::fs::{self, errno_for};
use super::{arg, errno as err, read_iovecs, slot_ok, write_u32, MEM};
use crate::interp::{Caller, Trap, Value};

/// `filetype::socket_stream`.
pub(crate) const FILETYPE_SOCKET_STREAM: u8 = 6;
/// `rights::sock_shutdown` and `rights::sock_accept`.
const SOCK_SHUTDOWN: u64 = 1 << 28;
const SOCK_ACCEPT: u64 = 1 << 29;
/// The rights a socket fd reports: what the calls on it need.
pub(crate) const SOCK_RIGHTS: u64 = fs::rights::FD_READ
    | fs::rights::FD_WRITE
    | fs::rights::FD_FDSTAT_SET_FLAGS
    | fs::rights::POLL_FD_READWRITE
    | SOCK_SHUTDOWN
    | SOCK_ACCEPT;

/// One socket fd.
pub(crate) enum Sock {
    /// A listener the host opened. `ready` holds a connection `poll_oneoff` accepted to learn the listener was
    /// readable (std has no other way to ask), which the next `sock_accept` hands out.
    Listener { l: TcpListener, ready: Option<TcpStream>, nonblock: bool },
    /// A connection `sock_accept` returned.
    Stream { s: TcpStream, nonblock: bool },
}

impl Sock {
    pub(crate) fn nonblock(&self) -> bool {
        match self {
            Sock::Listener { nonblock, .. } | Sock::Stream { nonblock, .. } => *nonblock,
        }
    }

    /// `fd_fdstat_set_flags`: only `NONBLOCK` means anything on a socket.
    pub(crate) fn set_flags(&mut self, flags: u16) -> Result<(), i32> {
        let on = flags & fs::fdflags::NONBLOCK != 0;
        let r = match self {
            Sock::Listener { l, nonblock, .. } => {
                *nonblock = on;
                l.set_nonblocking(on)
            }
            Sock::Stream { s, nonblock } => {
                *nonblock = on;
                s.set_nonblocking(on)
            }
        };
        r.map_err(|e| errno_for(&e))
    }

    /// For `poll_oneoff`: is a read ready, and how many bytes (a hang-up is ready with 0 and `hangup`)?
    /// `None` while it would wait. Asked without blocking; the socket's own mode is put back after.
    pub(crate) fn read_ready(&mut self) -> Option<Result<(u64, bool), i32>> {
        match self {
            Sock::Listener { l, ready, nonblock } => {
                if ready.is_some() {
                    return Some(Ok((1, false)));
                }
                if let Err(e) = l.set_nonblocking(true) {
                    return Some(Err(errno_for(&e)));
                }
                let got = l.accept();
                let _ = l.set_nonblocking(*nonblock);
                match got {
                    Ok((s, _)) => {
                        *ready = Some(s);
                        Some(Ok((1, false)))
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
                    Err(e) => Some(Err(errno_for(&e))),
                }
            }
            Sock::Stream { s, nonblock } => {
                if let Err(e) = s.set_nonblocking(true) {
                    return Some(Err(errno_for(&e)));
                }
                let mut probe = [0u8; 1];
                let got = s.peek(&mut probe);
                let _ = s.set_nonblocking(*nonblock);
                match got {
                    Ok(0) => Some(Ok((0, true))),
                    Ok(n) => Some(Ok((n as u64, false))),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
                    Err(e) => Some(Err(errno_for(&e))),
                }
            }
        }
    }
}

fn ret(results: &mut [Value], code: i32) -> Result<(), Trap> {
    super::errno(results, code)
}

/// What a socket call answers for an fd that is not a socket: no fd at all is BADF, any other fd NOTSOCK.
fn not_a_socket(table: &fs::FdTable, fd: i32) -> i32 {
    if table.get(fd).is_some() { err::NOTSOCK } else { err::BADF }
}

/// `sock_accept(fd, flags, out_fd)`. `flags` may hold only `NONBLOCK`, which the new connection starts with.
pub fn sock_accept(table: &mut fs::FdTable, c: &mut Caller<'_>, args: &[Value], results: &mut [Value]) -> Result<(), Trap> {
    let (fd, flags, out) = (arg(args, 0), arg(args, 1) as u16, arg(args, 2) as u32);
    if !slot_ok(c, out, 4) {
        return ret(results, err::FAULT);
    }
    if flags & !fs::fdflags::NONBLOCK != 0 {
        return ret(results, err::INVAL);
    }
    let stream = match table.sock(fd) {
        Some(Sock::Listener { l, ready, .. }) => match ready.take() {
            Some(s) => s,
            None => match l.accept() {
                Ok((s, _)) => s,
                Err(e) => return ret(results, errno_for(&e)),
            },
        },
        Some(Sock::Stream { .. }) => return ret(results, err::INVAL),
        None => return ret(results, not_a_socket(table, fd)),
    };
    let nonblock = flags & fs::fdflags::NONBLOCK != 0;
    // An accepted socket may inherit the listener's non-blocking mode on some hosts; it starts as asked.
    if let Err(e) = stream.set_nonblocking(nonblock) {
        return ret(results, errno_for(&e));
    }
    let new = table.insert_sock(Sock::Stream { s: stream, nonblock });
    if write_u32(c, out, new as u32).is_none() {
        // Checked above; unreachable unless the memory shrank, which it cannot.
        table.close(new);
        return ret(results, err::FAULT);
    }
    ret(results, err::SUCCESS)
}

/// `recv` flags.
const RECV_PEEK: u16 = 1 << 0;
const RECV_WAITALL: u16 = 1 << 1;

/// Read from a connection into the guest's iovecs, straight into guest memory. Without `WAITALL`, one read,
/// into the first non-empty buffer, as a socket read returns what has arrived; with it, until every buffer is
/// full or the peer is done. Every buffer and the count's slot are checked before anything is received, so a
/// wild one is FAULT with nothing consumed (C71, C2).
fn recv_into(
    s: &mut TcpStream,
    c: &mut Caller<'_>,
    iovs: u32,
    n: u32,
    flags: u16,
    nread: u32,
    extra_slot: Option<u32>,
) -> Result<u32, i32> {
    let vecs = read_iovecs(c, iovs, n).ok_or(err::FAULT)?;
    if !slot_ok(c, nread, 4)
        || extra_slot.is_some_and(|p| !slot_ok(c, p, 2))
        || vecs.iter().any(|&(p, l)| c.write(MEM, u64::from(p), l as usize).is_none())
    {
        return Err(err::FAULT);
    }
    let mut total: u32 = 0;
    for (ptr, len) in vecs {
        if len == 0 {
            continue;
        }
        let Some(dst) = c.write(MEM, u64::from(ptr), len as usize) else {
            return Err(err::FAULT); // checked above
        };
        let mut filled = 0usize;
        while filled < dst.len() {
            let got = if flags & RECV_PEEK != 0 { s.peek(&mut dst[filled..]) } else { s.read(&mut dst[filled..]) };
            match got {
                Ok(0) => break,
                Ok(k) => filled += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // What arrived before the error is the guest's; the error is reported only when nothing did.
                Err(e) if total == 0 && filled == 0 => return Err(errno_for(&e)),
                Err(_) => break,
            }
            if flags & RECV_WAITALL == 0 || flags & RECV_PEEK != 0 {
                break;
            }
        }
        total = total.saturating_add(filled as u32);
        if flags & RECV_WAITALL == 0 || filled < len as usize {
            break;
        }
    }
    Ok(total)
}

/// Write the guest's iovecs to a connection. What went out before a failure is counted; the failure is reported
/// only when nothing did (a non-blocking socket that took part of the data is a short write, not AGAIN).
fn send_from(s: &mut TcpStream, c: &Caller<'_>, iovs: u32, n: u32, nwritten: u32) -> Result<u32, i32> {
    let vecs = read_iovecs(c, iovs, n).ok_or(err::FAULT)?;
    if !slot_ok(c, nwritten, 4) || vecs.iter().any(|&(p, l)| c.read(MEM, u64::from(p), l as usize).is_none()) {
        return Err(err::FAULT);
    }
    let mut total: u32 = 0;
    for (ptr, len) in vecs {
        let Some(src) = c.read(MEM, u64::from(ptr), len as usize) else {
            return Err(err::FAULT); // checked above
        };
        let mut sent = 0usize;
        while sent < src.len() {
            match s.write(&src[sent..]) {
                Ok(0) => break,
                Ok(k) => sent += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if total == 0 && sent == 0 => return Err(errno_for(&e)),
                Err(_) => break,
            }
        }
        total = total.saturating_add(sent as u32);
        if sent < src.len() {
            break;
        }
    }
    Ok(total)
}

/// `sock_recv(fd, ri_data, ri_data_len, ri_flags, ro_datalen, ro_flags)`.
pub fn sock_recv(table: &mut fs::FdTable, c: &mut Caller<'_>, args: &[Value], results: &mut [Value]) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let (iovs, n, flags) = (arg(args, 1) as u32, arg(args, 2) as u32, arg(args, 3) as u16);
    let (out_len, out_flags) = (arg(args, 4) as u32, arg(args, 5) as u32);
    if flags & !(RECV_PEEK | RECV_WAITALL) != 0 {
        return ret(results, err::INVAL);
    }
    let r = match table.sock(fd) {
        Some(Sock::Stream { s, .. }) => recv_into(s, c, iovs, n, flags, out_len, Some(out_flags)),
        Some(Sock::Listener { .. }) => Err(err::NOTCONN),
        None => Err(not_a_socket(table, fd)),
    };
    match r {
        Ok(total) => {
            // Checked before the receive: neither write can fail.
            let _ = write_u32(c, out_len, total);
            if let Some(d) = c.write(MEM, u64::from(out_flags), 2) {
                d.fill(0); // no `RECV_DATA_TRUNCATED`: a stream truncates nothing
            }
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, e),
    }
}

/// `sock_send(fd, si_data, si_data_len, si_flags, so_datalen)`. Preview 1 defines no send flag.
pub fn sock_send(table: &mut fs::FdTable, c: &mut Caller<'_>, args: &[Value], results: &mut [Value]) -> Result<(), Trap> {
    let fd = arg(args, 0);
    let (iovs, n, flags, out) = (arg(args, 1) as u32, arg(args, 2) as u32, arg(args, 3), arg(args, 4) as u32);
    if flags as u16 != 0 {
        return ret(results, err::INVAL);
    }
    let r = match table.sock(fd) {
        Some(Sock::Stream { s, .. }) => send_from(s, c, iovs, n, out),
        Some(Sock::Listener { .. }) => Err(err::NOTCONN),
        None => Err(not_a_socket(table, fd)),
    };
    match r {
        Ok(total) => {
            let _ = write_u32(c, out, total); // checked before the send
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, e),
    }
}

/// `sock_shutdown(fd, how)`: `how` is `RD` (1), `WR` (2) or both.
pub fn sock_shutdown(table: &mut fs::FdTable, args: &[Value], results: &mut [Value]) -> Result<(), Trap> {
    let (fd, how) = (arg(args, 0), arg(args, 1) as u8);
    let how = match how {
        1 => Shutdown::Read,
        2 => Shutdown::Write,
        3 => Shutdown::Both,
        _ => return ret(results, err::INVAL),
    };
    let r = match table.sock(fd) {
        Some(Sock::Stream { s, .. }) => s.shutdown(how).map_err(|e| errno_for(&e)),
        Some(Sock::Listener { .. }) => Err(err::NOTCONN),
        None => Err(not_a_socket(table, fd)),
    };
    ret(results, r.err().unwrap_or(err::SUCCESS))
}

/// `fd_read` / `fd_write` on a socket fd: a receive or a send with no flags. `None` when `fd` is no socket.
pub(crate) fn fd_rw(
    table: &mut fs::FdTable,
    c: &mut Caller<'_>,
    args: &[Value],
    results: &mut [Value],
    write: bool,
) -> Option<Result<(), Trap>> {
    let fd = arg(args, 0);
    let (iovs, n, out) = (arg(args, 1) as u32, arg(args, 2) as u32, arg(args, 3) as u32);
    let r = match table.sock(fd)? {
        Sock::Stream { s, .. } if write => send_from(s, c, iovs, n, out),
        Sock::Stream { s, .. } => recv_into(s, c, iovs, n, 0, out, None),
        Sock::Listener { .. } => Err(err::NOTCONN),
    };
    Some(match r {
        Ok(total) => {
            let _ = write_u32(c, out, total); // checked before the transfer
            ret(results, err::SUCCESS)
        }
        Err(e) => ret(results, e),
    })
}

/// `fd_fdstat_get` on a socket fd. `None` when `fd` is no socket.
pub(crate) fn fdstat(table: &mut fs::FdTable, c: &mut Caller<'_>, fd: i32, buf: u32, results: &mut [Value]) -> Option<Result<(), Trap>> {
    let nonblock = table.sock(fd)?.nonblock();
    let Some(dst) = c.write(MEM, u64::from(buf), 24) else {
        return Some(ret(results, err::FAULT));
    };
    dst.fill(0);
    dst[0] = FILETYPE_SOCKET_STREAM;
    let flags = if nonblock { fs::fdflags::NONBLOCK } else { 0 };
    dst[2..4].copy_from_slice(&flags.to_le_bytes());
    dst[8..16].copy_from_slice(&SOCK_RIGHTS.to_le_bytes());
    Some(ret(results, err::SUCCESS))
}
