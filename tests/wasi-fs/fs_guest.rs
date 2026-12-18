// SPDX-License-Identifier: MIT OR Apache-2.0
//! A WASI guest built by a real toolchain that uses files the way a program does, through Rust's `std::fs` and
//! wasi-libc (W19 step 3, phase 1). Not a hand-written fd 3: wasi-libc finds the preopen named `/` itself and
//! resolves relative and absolute paths against it, which is what a guest in the browser runner relies on.
//!
//! It expects `in/data.txt` and `in/more.txt`, and prints one line per step; it leaves `out/result.txt` and
//! `out/log.txt`. `scripts/web-check.ts` builds it fresh (never a committed binary), runs it in the runner on the
//! virtual tree and on the CLI with a host directory as `/`, and requires the same output and the same files:
//!
//! ```text
//! rustc --target wasm32-wasip1 --edition 2024 -C opt-level=s tests/wasi-fs/fs_guest.rs -o fs_guest.wasm
//! ```

use std::fs;
use std::io::{ErrorKind, Write};

fn kind(r: std::io::Result<impl Sized>) -> String {
    match r {
        Ok(_) => String::from("ok"),
        Err(e) => format!("{:?}", e.kind()),
    }
}

fn main() {
    let rel = fs::read_to_string("in/data.txt").unwrap_or_default();
    println!("read relative: {rel:?}");
    println!("read absolute: {:?}", fs::read_to_string("/in/data.txt").unwrap_or_default());

    let mut names: Vec<String> =
        fs::read_dir("in").map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    println!("listed: {names:?}");

    println!("mkdir -p: {}", kind(fs::create_dir_all("out/deep")));
    println!("write: {}", kind(fs::write("out/deep/result.txt", format!("{} bytes in", rel.len()))));
    for line in ["one", "two"] {
        let f = fs::OpenOptions::new().append(true).create(true).open("out/log.txt");
        println!("append {line}: {}", kind(f.and_then(|mut f| writeln!(f, "{line}"))));
    }
    println!("rename: {}", kind(fs::rename("out/deep/result.txt", "out/result.txt")));
    println!("rmdir: {}", kind(fs::remove_dir("out/deep")));
    println!("size: {:?}", fs::metadata("out/result.txt").map(|m| m.len()).ok());
    println!("is dir: {:?}", fs::metadata("out").map(|m| m.is_dir()).ok());
    println!("remove a file: {}", kind(fs::remove_file("in/more.txt")));
    println!("missing: {}", kind(fs::read("missing.txt")));
    println!("rmdir non-empty: {}", kind(fs::remove_dir("out")));
    println!("escape: {}", kind(fs::read("../outside.txt")));
    let not_found = fs::read("in/more.txt").err().map(|e| e.kind()) == Some(ErrorKind::NotFound);
    println!("removed is gone: {not_found}");
}
