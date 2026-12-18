// SPDX-License-Identifier: MIT OR Apache-2.0
// rsxtk's `work.rs` (letter C65): sort, a HashMap and `format!`, built for wasm32-wasip1 at opt-level 3.
use std::collections::HashMap;
fn main() {
    let mut x: u64 = 88172645463325252;
    let mut v: Vec<u64> = (0..200_000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % 1_000_000 }).collect();
    v.sort_unstable();
    let mut counts: HashMap<u64, u32> = HashMap::new();
    for n in &v { *counts.entry(n % 1000).or_insert(0) += 1; }
    let words: Vec<String> = v.iter().take(20_000).map(|n| format!("w{n}")).collect();
    println!("{} {} {} {}", v[0], v[v.len() - 1], counts.len(), words.join(",").len());
}
