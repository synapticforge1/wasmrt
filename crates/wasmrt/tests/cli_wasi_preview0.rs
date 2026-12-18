// SPDX-License-Identifier: MIT OR Apache-2.0
//! WASI preview 0 from a module a real toolchain made (W18's gap; contract v54, `interop-wasi.md` §3.8b).
//! `tests/wasi-p0/p0_guest.wasm` is rustc's build of `p0_guest.rs` (its header has the command): it imports only
//! from `wasi_unstable` and reads and writes preview 0's own layouts: `fd_seek`'s `whence`, the 56-byte `filestat`
//! and the 56-byte clock subscription. The expected text is wasmtime's with `-S preview0`, byte for byte (measured
//! 2026-12-18). Answered with preview 1's layouts, lines 1-6 and 8-10 differ and `poll_oneoff` fails with INVAL.

use std::process::Command;

const EXPECTED: &str = "seek set 3 -> 3
byte at 3 -> 3
seek cur +2 -> 6
seek end -1 -> 9
fd_filestat size -> 10
fd_filestat nlink -> 1
fd_filestat filetype -> 4
guard after 56 bytes -> 4242
path_filestat size -> 10
poll events -> 1
poll userdata -> 99
poll error -> 0
poll type -> 0
preview 0 done
";

#[test]
fn a_toolchain_made_preview_0_guest_gets_preview_0s_layouts() {
    let guest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/wasi-p0/p0_guest.wasm");
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("wasmrt_p0_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let out = Command::new(env!("CARGO_BIN_EXE_wasmrt"))
        .args(["wasi", "--dir", dir.to_str().unwrap(), guest.to_str().unwrap()])
        .output()
        .expect("run wasmrt");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED);
    // The guest removes its file: nothing is left behind.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let _ = std::fs::remove_dir(&dir);
}
