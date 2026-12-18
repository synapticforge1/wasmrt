//! The runner's wasm stack: 256 KiB, not the toolchain's default 1 MiB (W19). Measured for 5.2.0 on Bun 1.4.5:
//! a guest call level costs the runner up to ~305 B of stack (`call_indirect`; a plain `call` ~242 B), so the
//! 512-deep call cap (`ResourceLimits::default`) needs ~156 KB, and 256 KiB keeps ~100 KB for the deepest
//! level's own work (a WASI call there was measured; it traps "call stack exhausted" at the cap, never
//! overruns). At 128 KiB, `call_indirect` overran at 430 deep: an out-of-bounds access in the host, after which
//! the runner is unusable. Memory at rest: 1,088 KiB → 320 KiB. `scripts/web-check.ts` probes it on every run.
//! ⚠️ A larger call cap, or a costlier call path, needs this raised with it.

fn main() {
    // Only for a wasm build: a native `cargo test` of this crate links nothing here.
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|f| f.split(',').any(|f| f == "wasm")) {
        println!("cargo:rustc-link-arg-cdylib=-zstack-size=262144");
    }
}
