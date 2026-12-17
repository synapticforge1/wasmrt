// SPDX-License-Identifier: MIT OR Apache-2.0
//! 🔒 Contract v51 (2026-12-17; letter C68, owner: "add the '--preload name=path' feature"): `--preload NAME=PATH`
//! instantiates PATH before the main module, and the main module imports its exports from NAME, as
//! `wasmtime run --preload` does (wasmtime 51 measured on the same modules: 42 from the call, status 42 from the
//! command, and a link failure without the preload). Each preload is pinned and validated like the main module.

use std::process::{Command, Output};

fn dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wasmrt_preload_{}", std::process::id()));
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

const LIB: &str = r#"(module (func (export "double") (param i32) (result i32) (i32.mul (local.get 0) (i32.const 2))))"#;

/// Imports from the FIRST preload, so a chain works only if preloads link in order.
const LIB2: &str = r#"(module (import "lib" "double" (func $d (param i32) (result i32)))
  (func (export "quad") (param i32) (result i32) (call $d (call $d (local.get 0)))))"#;

const MAIN: &str = r#"(module (import "lib" "double" (func $d (param i32) (result i32)))
  (func (export "go") (param i32) (result i32) (call $d (local.get 0))))"#;

const MAIN2: &str = r#"(module (import "lib2" "quad" (func $q (param i32) (result i32)))
  (func (export "go") (param i32) (result i32) (call $q (local.get 0))))"#;

/// A WASI command: exits with the preload's answer.
const CMD: &str = r#"(module (import "lib" "double" (func $d (param i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (func (export "_start") (call $exit (call $d (i32.const 21)))))"#;

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn an_export_call_imports_from_a_preload() {
    let (lib, main) = (write("lib.wat", LIB), write("main.wat", MAIN));
    let spec = format!("lib={lib}");
    let o = wasmrt(&["run", "--preload", &spec, &main, "go", "21"]);
    assert_eq!((o.status.code(), stdout(&o).as_str()), (Some(0), "42"), "{}", stderr(&o));
    // The bare-path spelling takes it too.
    let o = wasmrt(&["--preload", &spec, &main, "go", "5"]);
    assert_eq!((o.status.code(), stdout(&o).as_str()), (Some(0), "10"), "{}", stderr(&o));
}

#[test]
fn a_wasi_command_imports_from_a_preload() {
    let (lib, cmd) = (write("lib_w.wat", LIB), write("cmd.wat", CMD));
    let o = wasmrt(&["--preload", &format!("lib={lib}"), &cmd]);
    assert_eq!(o.status.code(), Some(42), "{}", stderr(&o));
    let o = wasmrt(&["wasi", "--preload", &format!("lib={lib}"), &cmd]);
    assert_eq!(o.status.code(), Some(42), "{}", stderr(&o));
}

#[test]
fn preloads_link_in_order() {
    let (lib, lib2, main) = (write("lib_c.wat", LIB), write("lib2.wat", LIB2), write("main2.wat", MAIN2));
    let (a, b) = (format!("lib={lib}"), format!("lib2={lib2}"));
    let o = wasmrt(&["run", "--preload", &a, "--preload", &b, &main, "go", "3"]);
    assert_eq!((o.status.code(), stdout(&o).as_str()), (Some(0), "12"), "{}", stderr(&o));
    // The other order: `lib2` cannot import `lib` before it exists.
    let o = wasmrt(&["run", "--preload", &b, "--preload", &a, &main, "go", "3"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("--preload lib2"), "{}", stderr(&o));
}

#[test]
fn a_missing_or_misnamed_preload_fails_the_run() {
    let main = write("main_m.wat", MAIN);
    let missing = dir().join("nope.wat").to_string_lossy().into_owned();
    let o = wasmrt(&["run", "--preload", &format!("lib={missing}"), &main, "go", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("--preload lib: cannot read"), "{}", stderr(&o));
    // Published under another name, the import is unknown.
    let lib = write("lib_m.wat", LIB);
    let o = wasmrt(&["run", "--preload", &format!("other={lib}"), &main, "go", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("unknown import"), "{}", stderr(&o));
}

#[test]
fn a_preload_is_validated_like_the_module() {
    let main = write("main_v.wat", MAIN);
    let bad = dir().join("bad.wasm");
    std::fs::write(&bad, b"\0asm\x01\0\0\0\x01").expect("write a truncated module");
    let o = wasmrt(&["run", "--preload", &format!("lib={}", bad.to_string_lossy()), &main, "go", "1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("decode failed"), "{}", stderr(&o));
}

#[test]
fn a_malformed_or_misplaced_preload_is_refused() {
    let main = write("main_f.wat", MAIN);
    for spec in ["lib", "=x.wat", "lib="] {
        let o = wasmrt(&["run", "--preload", spec, &main, "go", "1"]);
        assert_eq!(o.status.code(), Some(1), "{spec}");
        assert!(stderr(&o).contains("expected NAME=PATH"), "{spec}: {}", stderr(&o));
    }
    let o = wasmrt(&["run", "--preload"]);
    assert!(stderr(&o).contains("--preload needs NAME=PATH"), "{}", stderr(&o));
    // After the guest's first argument it would go to the guest and never apply, so it is an error (§2.4a).
    let (lib, cmd) = (write("lib_p.wat", LIB), write("cmd_p.wat", CMD));
    let o = wasmrt(&[&cmd, "x", "--preload", &format!("lib={lib}")]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("`--preload` came after a non-flag argument"), "{}", stderr(&o));
}
