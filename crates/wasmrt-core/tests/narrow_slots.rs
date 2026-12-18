// SPDX-License-Identifier: MIT OR Apache-2.0
//! W20 option B: a body whose every value is a number runs on 8-byte slots; any other body runs on 16-byte
//! slots. Each crossing between the two converts, and none may lose a bit:
//!
//! - a full 64-bit value (an i64 with its top bit set, an f64 NaN with a payload) crosses calls, `call_indirect`,
//!   tail calls, globals and `select` intact;
//! - an `externref` (a host reference sits above the low 64 bits) held by a wide frame survives a call into a
//!   narrow one, and comes back from a wide callee to a wide caller through a narrow one only as a number;
//! - a body that names a reference anywhere (a local, a block type, a callee's type, a global) stays wide.

use wasmrt_core::interp::{externalize, host_ref, i32_value, i64_value, Imports, Instance, ResourceLimits, Value};

const SRC: &str = r#"(module
  (type $ii (func (param i64) (result i64)))
  (table 2 funcref)
  (elem (i32.const 0) $twice $flip)
  (global $g (mut i64) (i64.const 0))
  (global $r (mut externref) (ref.null extern))
  ;; narrow: numbers only
  (func $twice (type $ii) (i64.add (local.get 0) (local.get 0)))
  (func $flip (type $ii) (i64.xor (local.get 0) (i64.const -1)))
  (func (export "via_table") (param i64 i32) (result i64)
    (call_indirect (type $ii) (local.get 0) (local.get 1)))
  (func (export "via_global") (param i64) (result i64)
    (global.set $g (local.get 0))
    (global.get $g))
  (func (export "pick") (param i64 i64 i32) (result i64)
    (select (local.get 0) (local.get 1) (local.get 2)))
  (func (export "f64_bits") (param f64) (result i64)
    (i64.reinterpret_f64 (call $id_f64 (local.get 0))))
  (func $id_f64 (param f64) (result f64) (local.get 0))
  (func (export "tail") (param i64) (result i64)
    (return_call $flip (local.get 0)))
  ;; narrow, calling a wide body that holds a reference
  (func (export "count_null") (result i32)
    (call $is_null_r))
  ;; wide: an externref global and a reference result
  (func $is_null_r (result i32) (ref.is_null (global.get $r)))
  ;; wide: keeps an externref in a local across a call into a narrow body
  (func (export "keep") (param $x externref) (param $n i64) (result externref i64)
    (local $k i64)
    (local.set $k (call $twice (local.get $n)))
    (global.set $r (local.get $x))
    (local.get $x)
    (local.get $k))
  ;; wide: an i64 into a narrow body by a tail call
  (func (export "wide_tail") (param externref i64) (result i64)
    (return_call $twice (local.get 1)))
)
"#;

fn instance() -> Instance {
    let bytes = wasmrt_core::wat::assemble(SRC.as_bytes()).expect("assemble");
    let module = wasmrt_core::module::decode(&bytes).expect("decode");
    Instance::new_with(module, Imports::new(), ResourceLimits::defaults()).expect("instantiate")
}

const TOP: i64 = i64::MIN | 0x1234_5678_9abc;

#[test]
fn a_full_64_bit_value_crosses_every_boundary() {
    let mut inst = instance();
    let one = |inst: &mut Instance, f: &str, args: &[Value]| inst.invoke(f, args).expect(f)[0];
    assert_eq!(one(&mut inst, "via_table", &[i64_value(TOP), i32_value(0)]), i64_value(TOP.wrapping_add(TOP)));
    assert_eq!(one(&mut inst, "via_table", &[i64_value(TOP), i32_value(1)]), i64_value(!TOP));
    assert_eq!(one(&mut inst, "via_global", &[i64_value(TOP)]), i64_value(TOP));
    assert_eq!(one(&mut inst, "pick", &[i64_value(TOP), i64_value(7), i32_value(1)]), i64_value(TOP));
    assert_eq!(one(&mut inst, "pick", &[i64_value(TOP), i64_value(7), i32_value(0)]), i64_value(7));
    let nan = 0x7ff8_dead_beef_0001u64;
    assert_eq!(one(&mut inst, "f64_bits", &[Value::from(nan)]), Value::from(nan));
    assert_eq!(one(&mut inst, "tail", &[i64_value(TOP)]), i64_value(!TOP));
}

#[test]
fn a_reference_above_64_bits_survives_a_narrow_call() {
    let mut inst = instance();
    let r = externalize(host_ref(0xfeed_f00d_1234_5678));
    assert!(r > Value::from(u64::MAX), "the reference must need more than 64 bits");
    assert_eq!(inst.invoke("count_null", &[]).expect("count_null"), [i32_value(1)]);
    let out = inst.invoke("keep", &[r, i64_value(TOP)]).expect("keep");
    assert_eq!(out, [r, i64_value(TOP.wrapping_add(TOP))]);
    // The global now holds it: the narrow caller sees "not null" through the wide callee.
    assert_eq!(inst.invoke("count_null", &[]).expect("count_null"), [i32_value(0)]);
    assert_eq!(inst.invoke("wide_tail", &[r, i64_value(TOP)]).expect("wide_tail"), [i64_value(TOP.wrapping_add(TOP))]);
}
