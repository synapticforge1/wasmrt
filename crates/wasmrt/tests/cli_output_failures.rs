// SPDX-License-Identifier: MIT OR Apache-2.0
//! 🔒 Contract v47, §2.3: **output that could not be written is a FAILURE** (exit 1, named on stderr), and a
//! run that already failed keeps its status. Before: a WASI guest whose stdout lost its reader (`| head -1`) or
//! was closed (`>&-`) exited 0, and the CLI's own `println!` would have panicked (exit 101). Contract v52: on unix a
//! stdout closed BEFORE wasmrt starts is `/dev/null` (Rust's start-up), so that one case exits 0, as documented.
//! Also wazmrt's finding (a), letter C64: a `proc_exit` in the module's START function ends the run with its
//! status (it was "instantiation failed", exit 1). wasmtime 51 exits 7 there too.

use std::io::Read;
use std::process::{Command, Stdio};

fn write_temp(name: &str, text: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wasmrt_out_{}", std::process::id()));
    std::fs::create_dir_all(&d).expect("scratch dir");
    let p = d.join(name);
    std::fs::write(&p, text).expect("write fixture");
    p
}

/// Writes 20,000 lines of 70 bytes to fd 1, ignoring every errno — the guest does not notice.
const MANY: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $w (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 64) "line line line line line line line line line line line line line line\n")
  (func (export "_start") (local $i i32)
    (i32.store (i32.const 0) (i32.const 64)) (i32.store (i32.const 4) (i32.const 70))
    (loop $l
      (drop (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br_if $l (i32.lt_u (local.get $i) (i32.const 20000))))))"#;

#[test]
fn a_guest_whose_reader_went_away_fails_the_run() {
    let p = write_temp("many.wat", MANY);
    let mut child = Command::new(env!("CARGO_BIN_EXE_wasmrt"))
        .arg(&p)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wasmrt");
    let mut first = [0u8; 70];
    child.stdout.take().expect("stdout").read_exact(&mut first).expect("the first line");
    // The reader is gone (dropped above); the rest of the output cannot be written.
    let mut err = String::new();
    child.stderr.take().expect("stderr").read_to_string(&mut err).expect("stderr");
    let status = child.wait().expect("wait");
    assert_eq!(status.code(), Some(1), "stderr: {err}");
    assert!(err.contains("stdout lost its reader"), "stderr: {err}");
}

#[test]
fn a_proc_exit_in_the_start_function_is_the_run_s_status() {
    let p = write_temp(
        "start_exit.wat",
        r#"(module
          (import "wasi_snapshot_preview1" "proc_exit" (func $x (param i32)))
          (memory (export "memory") 1)
          (func $init (call $x (i32.const 7)))
          (start $init)
          (func (export "_start") unreachable))"#,
    );
    let out = Command::new(env!("CARGO_BIN_EXE_wasmrt")).arg(&p).output().expect("spawn wasmrt");
    assert_eq!(out.status.code(), Some(7), "stderr: {}", String::from_utf8_lossy(&out.stderr));
}

/// 🔒 Contract v52 (owner, 2026-12-17: "we want errors known, and described to the user"): on unix a stdout
/// closed BEFORE wasmrt starts cannot be seen. Rust's start-up puts `/dev/null` on it, so the output is discarded
/// and the run exits 0, as in wasmtime; `--help` says so. Pinned here so a change to it is a decision, not a drift.
/// (A closed stdout cannot be made with `Command`, so this goes through `sh`. On Windows it is detected: exit 1,
/// measured by hand, `wasmrt m.wat >&-` in Git Bash.)
#[cfg(unix)]
#[test]
fn on_unix_a_stdout_closed_at_start_is_dev_null_as_documented() {
    let exe = env!("CARGO_BIN_EXE_wasmrt");
    let p = write_temp("many2.wat", MANY);
    let out = Command::new("sh").arg("-c").arg(format!("'{exe}' '{}' >&-", p.display())).output().expect("sh");
    assert_eq!(out.status.code(), Some(0), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let out = Command::new("sh").arg("-c").arg(format!("'{exe}' --version >&-")).output().expect("sh");
    assert_eq!(out.status.code(), Some(0), "the CLI's own output the same");
    // The guest's write succeeds (errno 0): it exits with fd_write's errno.
    let q = write_temp(
        "errno.wat",
        r#"(module
          (import "wasi_snapshot_preview1" "fd_write" (func $w (param i32 i32 i32 i32) (result i32)))
          (import "wasi_snapshot_preview1" "proc_exit" (func $x (param i32)))
          (memory (export "memory") 1)
          (data (i32.const 64) "hi\n")
          (func (export "_start")
            (i32.store (i32.const 0) (i32.const 64)) (i32.store (i32.const 4) (i32.const 3))
            (call $x (call $w (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))"#,
    );
    let out = Command::new("sh").arg("-c").arg(format!("'{exe}' '{}' >&-", q.display())).output().expect("sh");
    assert_eq!(out.status.code(), Some(0));
}

/// Output sent to `/dev/null` on purpose is a success: a shell's `>/dev/null` (write-only), a read-write
/// `/dev/null` on all three fds (as `daemon(3)` opens it), and a closed stderr nobody writes to.
#[cfg(unix)]
#[test]
fn output_sent_to_dev_null_on_purpose_is_a_success() {
    let p = write_temp("many3.wat", MANY);
    let exe = env!("CARGO_BIN_EXE_wasmrt");
    for redirect in [">/dev/null", "<>/dev/null >&0 2>&0"] {
        let out =
            Command::new("sh").arg("-c").arg(format!("'{exe}' '{}' {redirect}", p.display())).output().expect("sh");
        assert_eq!(out.status.code(), Some(0), "{redirect}: {}", String::from_utf8_lossy(&out.stderr));
    }
    let out = Command::new("sh").arg("-c").arg(format!("'{exe}' '{}' 2>&-", p.display())).output().expect("sh");
    assert_eq!(out.status.code(), Some(0), "a closed stderr nobody writes to fails nothing");
}

/// 🔒 Contract v49, §2.3 row 1 (owner, 2026-12-04: "I want the proc_exit(256) to align with wasmtime"): a
/// `proc_exit` status is the process's when it is 0..=125; any other is an error, exit 1, as in wasmtime 51
/// (measured: 125 → 125, 126 / 255 / 256 / -1 → 1). It was `n & 0xff`: 256 exited 0, a failure read as success.
#[test]
fn a_proc_exit_status_outside_0_to_125_is_an_error_as_in_wasmtime() {
    for (n, want) in [(0, 0), (3, 3), (125, 125), (126, 1), (255, 1), (256, 1), (-1, 1)] {
        let p = write_temp(
            &format!("px{}.wat", n as u32),
            &format!(
                r#"(module (import "wasi_snapshot_preview1" "proc_exit" (func $x (param i32)))
                  (memory (export "memory") 1) (func (export "_start") (call $x (i32.const {n}))))"#
            ),
        );
        let out = Command::new(env!("CARGO_BIN_EXE_wasmrt")).arg(&p).output().expect("spawn wasmrt");
        assert_eq!(out.status.code(), Some(want), "proc_exit({n})");
        if want == 1 && n != 1 {
            assert!(String::from_utf8_lossy(&out.stderr).contains("invalid exit status"), "proc_exit({n})");
        }
    }
}
