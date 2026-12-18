// SPDX-License-Identifier: MIT OR Apache-2.0
//! 🔒 Contract v54 (2026-12-17, W18): `--tcplisten <addr>` binds a TCP listener and hands it to the guest as the
//! next fd AFTER its preopened directories, so a libc's preopen scan still finds them. A host flag: refused in a
//! guest position (§2.4a's fourteenth name), and an address that is not an IP and a port is an error, rc 1.

use std::io::{Read, Write};
use std::process::{Command, Output, Stdio};

fn dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wasmrt_tcplisten_{}", std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch dir");
    d
}

fn write(name: &str, text: &str) -> String {
    let p = dir().join(name);
    std::fs::write(&p, text).expect("write fixture");
    p.to_string_lossy().into_owned()
}

fn wasmrt(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_wasmrt")).args(args).output().expect("run wasmrt")
}

/// Exits with `100 * (fd 3 is a preopen) + 10 * (fd 4 is a socket) + the bytes it echoed`, after accepting one
/// connection on fd 4 and sending back what it read.
const ECHO: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_prestat_get" (func $pre (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_fdstat_get" (func $stat (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "sock_accept" (func $acc (param i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "sock_recv" (func $recv (param i32 i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "sock_send" (func $send (param i32 i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (func (export "_start") (local $r i32) (local $c i32)
    (if (i32.eqz (call $pre (i32.const 3) (i32.const 100))) (then (local.set $r (i32.const 100))))
    (drop (call $stat (i32.const 4) (i32.const 100)))
    (if (i32.eq (i32.load8_u (i32.const 100)) (i32.const 6)) (then (local.set $r (i32.add (local.get $r) (i32.const 10)))))
    (if (call $acc (i32.const 4) (i32.const 0) (i32.const 200)) (then (call $exit (i32.const 1))))
    (local.set $c (i32.load (i32.const 200)))
    (i32.store (i32.const 300) (i32.const 400)) (i32.store (i32.const 304) (i32.const 3))
    (drop (call $recv (local.get $c) (i32.const 300) (i32.const 1) (i32.const 2) (i32.const 208) (i32.const 212)))
    (i32.store (i32.const 304) (i32.load (i32.const 208)))
    (drop (call $send (local.get $c) (i32.const 300) (i32.const 1) (i32.const 0) (i32.const 216)))
    (call $exit (i32.add (local.get $r) (i32.load (i32.const 216))))))"#;

#[test]
fn a_guest_finds_its_preopen_first_then_accepts_on_the_listener() {
    // A free port: bind, read it, release it, hand it to the CLI.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let addr = format!("127.0.0.1:{port}");
    let wat = write("echo.wat", ECHO);
    let d = dir();
    let child = Command::new(env!("CARGO_BIN_EXE_wasmrt"))
        .args(["--dir", d.to_str().unwrap(), "--tcplisten", &addr, "--yes", &wat])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wasmrt");
    let mut s = None;
    for _ in 0..200 {
        if let Ok(c) = std::net::TcpStream::connect(&addr) {
            s = Some(c);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let mut s = s.expect("the listener came up");
    s.write_all(b"abc").unwrap();
    let mut back = Vec::new();
    // A clean close, not a reset: the CLI closes the guest's sockets before it exits (W18).
    let read = s.read_to_end(&mut back);
    let out = child.wait_with_output().unwrap();
    read.expect("the connection closed cleanly");
    assert_eq!(back, b"abc", "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.code(), Some(113), "preopen at 3 (100), socket at 4 (10), 3 bytes echoed");
}

#[test]
fn an_address_that_is_not_an_ip_and_port_is_an_error() {
    let wat = write("noop.wat", r#"(module (memory (export "memory") 1) (func (export "_start")))"#);
    for bad in ["localhost", "8080", "127.0.0.1"] {
        let out = wasmrt(&["--tcplisten", bad, "--yes", &wat]);
        assert_eq!(out.status.code(), Some(1), "{bad}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("--tcplisten"), "{bad}: names the flag");
    }
}

#[test]
fn a_tcplisten_after_the_guests_first_argument_is_refused() {
    let wat = write("noop2.wat", r#"(module (memory (export "memory") 1) (func (export "_start")))"#);
    let out = wasmrt(&["--yes", &wat, "serve", "--tcplisten", "127.0.0.1:0"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("`--tcplisten` came after a non-flag argument"));
}
