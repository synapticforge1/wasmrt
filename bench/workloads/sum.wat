;; SPDX-License-Identifier: MIT OR Apache-2.0
;; rsxtk's `sum` (letter C65): 14 ops an iteration. `sum(n)` = 0 + 1 + ... + (n - 1).
(module
  (func (export "sum") (param $n i32) (result i64)
    (local $i i32) (local $acc i64)
    (block $done
      (loop $top
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (local.set $acc (i64.add (local.get $acc) (i64.extend_i32_u (local.get $i))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $top)))
    (local.get $acc)))
