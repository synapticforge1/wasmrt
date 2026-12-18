// SPDX-License-Identifier: MIT OR Apache-2.0
// rsxtk's `fib.rs` (letter C65), built for wasm32-wasip1 at opt-level 3.
fn fib(n: u32) -> u64 {
    if n < 2 { n as u64 } else { fib(n - 1) + fib(n - 2) }
}
fn main() {
    println!("{}", fib(std::hint::black_box(27)));
}
