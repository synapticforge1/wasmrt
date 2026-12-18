;; SPDX-License-Identifier: MIT OR Apache-2.0
;; A load/store loop (W16): each iteration stores i into a 64 KiB ring of i32s and adds back what it loads.
(module
  (memory 1)
  (func (export "ldst") (param $n i32) (result i32)
    (local $i i32) (local $a i32) (local $acc i32)
    (block $done
      (loop $top
        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
        (local.set $a (i32.and (i32.shl (local.get $i) (i32.const 2)) (i32.const 0xFFFC)))
        (i32.store (local.get $a) (local.get $i))
        (local.set $acc (i32.add (local.get $acc) (i32.load (local.get $a))))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $top)))
    (local.get $acc)))
