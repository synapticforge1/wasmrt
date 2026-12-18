// SPDX-License-Identifier: MIT OR Apache-2.0
//! W20: the register machine fuses two adjacent pairs into one op (`regs::fuse`): `add` then a load from the sum,
//! and a load then a store of the loaded value. A fused op must behave as the two did: the same results, every
//! slot written, and a trap in its SECOND half reported at the second instruction's offset, not the first's.
//!
//! The offsets below were measured with the CLI built before fusion (`8c942d5`), on this same text; the fused
//! build agreed on all eleven calls. With the step to the second op removed from the load + store arm, `ls64`
//! reports `0x5d` (the load) where `0x60` (the store) is right: checked, 2026-12-18.

use wasmrt_core::interp::{i32_value, i64_value, Imports, Instance, ResourceLimits, Trap};

const SRC: &str = r#"(module
  (memory 1)
  ;; load then store of the loaded value: the store traps
  (func (export "ls64") (param $from i32) (param $to i32)
    (i64.store (local.get $to) (i64.load (local.get $from))))
  (func (export "ls32") (param $from i32) (param $to i32)
    (i32.store offset=4 (local.get $to) (i32.load offset=8 (local.get $from))))
  ;; add then load from the sum: the load traps
  (func (export "al64") (param $a i32) (param $b i32) (result i64)
    (i64.load offset=16 (i32.add (local.get $a) (local.get $b))))
  (func (export "al32") (param $a i32) (param $b i32) (result i32)
    (i32.load (i32.add (local.get $a) (local.get $b))))
  ;; the stored address is the loaded value
  (func (export "self") (param $p i32) (result i32)
    (i32.store (i32.const 0) (local.get $p))
    (i32.store (i32.load (i32.const 0)) (i32.load (i32.const 0)))
    (i32.load (local.get $p))))
"#;

fn instance() -> Instance {
    let bytes = wasmrt_core::wat::assemble(SRC.as_bytes()).expect("assemble");
    let module = wasmrt_core::module::decode(&bytes).expect("decode");
    Instance::new_with(module, Imports::new(), ResourceLimits::defaults()).expect("instantiate")
}

/// The trap and the offset of the instruction it names.
fn trap_at(inst: &mut Instance, f: &str, args: &[i32]) -> (Trap, u32) {
    let args: Vec<_> = args.iter().map(|&a| i32_value(a)).collect();
    let e = inst.invoke(f, &args).expect_err("must trap");
    (e, inst.backtrace().first().expect("a frame").offset)
}

#[test]
fn a_fused_pair_traps_at_the_instruction_that_trapped() {
    let mut inst = instance();
    let oob = Trap::MemoryOutOfBounds;
    // The store traps (the second half), then the load (the first half).
    assert_eq!(trap_at(&mut inst, "ls64", &[8, 65536]), (oob.clone(), 0x60));
    assert_eq!(trap_at(&mut inst, "ls64", &[8, 65530]), (oob.clone(), 0x60));
    assert_eq!(trap_at(&mut inst, "ls64", &[65530, 8]), (oob.clone(), 0x5d));
    assert_eq!(trap_at(&mut inst, "ls32", &[8, 65532]), (oob.clone(), 0x6d));
    // The load traps (the second half of add + load).
    assert_eq!(trap_at(&mut inst, "al64", &[65000, 600]), (oob.clone(), 0x78));
    assert_eq!(trap_at(&mut inst, "al32", &[65530, 5]), (oob.clone(), 0x83));
    assert_eq!(trap_at(&mut inst, "self", &[65534]), (oob, 0x9a));
}

#[test]
fn a_fused_pair_computes_what_the_two_did() {
    let mut inst = instance();
    assert_eq!(inst.invoke("ls32", &[i32_value(0), i32_value(16)]), Ok(vec![]));
    assert_eq!(inst.invoke("al64", &[i32_value(100), i32_value(200)]), Ok(vec![i64_value(0)]));
    assert_eq!(inst.invoke("al32", &[i32_value(4), i32_value(4)]), Ok(vec![i32_value(0)]));
    // The loaded value is the store's address and its value: memory[100] = 100, read back.
    assert_eq!(inst.invoke("self", &[i32_value(100)]), Ok(vec![i32_value(100)]));
    // A value copied by load + store arrives whole: written at 64, copied to 184, read back through al64 (84 + 84 + 16).
    assert_eq!(inst.invoke("self", &[i32_value(64)]), Ok(vec![i32_value(64)]));
    assert_eq!(inst.invoke("ls64", &[i32_value(64), i32_value(184)]), Ok(vec![]));
    assert_eq!(inst.invoke("al64", &[i32_value(84), i32_value(84)]), Ok(vec![i64_value(64)]));
}
