//! The shared WebAssembly instruction table and the byte-code → IR decoder.
//!
//! Ported from wazmrt `src/opcode.zig` (T2). This is the single opcode authority the
//! runtime is built around (Option A — see `cmem/architecture.md`): the same [`Op`] enum
//! and [`Instr`] IR feed validation and the switch interpreter, and (in reverse) the
//! assembler. [`decode_body`] turns a function body's raw bytes into a flat `Vec<Instr>`
//! with pre-parsed immediates.
//!
//! **Invariant (do not drift):** [`Op`] values `0x16`–`0x17` and `0xD7`–`0xFA` are
//! **internal tags**, not wire bytes — they name ops whose real encoding is `0xFB`/`0xFC` +
//! a LEB sub-opcode. [`decode_body`] rejects a raw byte in either range (accepting one would
//! execute a non-standard encoding as a real instruction). [`Op::from_u8`] maps only real
//! single-byte opcodes; the prefix families construct their `Op` variant directly.
//!
//! Unlike wazmrt, immediates that own data (`br_table` labels, typed-`select` types,
//! `try_table` catches) hold a `Vec`, so dropping the IR frees them — there is no manual
//! `freeBody`. Control-flow nesting and branch-target resolution belong to validation,
//! not here.

use alloc::boxed::Box;
use alloc::vec::Vec;

use crate::reader::Reader;
use crate::types::{DecodeError, DecodeResult, ValType};

/// Defines the [`Op`] enum and [`Op::from_u8`] from one list, split into `wire`
/// (real single-byte opcodes, mapped by `from_u8`) and `internal` (tags whose wire form
/// is a `0xFB`/`0xFC` prefix + sub-opcode; enum-only, never produced by `from_u8`).
/// Each entry is `Variant = byte => "text.name"`. Keeping the **text name** in the same
/// table as the byte makes the binary and text spellings one authority, so the assembler's
/// reverse map cannot drift from the decoder (the discipline the oracle applies to its own
/// `decode_simd`-adjacent tables).
///
/// A name of `""` means the op has no text spelling of its own — the `0xFD`/`0xFE` family
/// tags, whose members are named by their sub-opcode tables. Empty names are excluded from
/// [`Op::from_text_name`].
macro_rules! define_ops {
    (
        wire { $($w:ident = $wv:literal => $wn:literal),* $(,)? }
        internal { $($i:ident = $iv:literal => $in:literal),* $(,)? }
    ) => {
        /// Every WebAssembly opcode, keyed by its binary byte (§5.4) for the single-byte
        /// forms and by an internal tag for the prefixed families.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        // ⚠️ **`u16`, not `u8`, and the reason is TAG SPACE — not speed.** 248 of 256 byte values
        // were assigned and wide-arithmetic took the last four, so the next proposal to add
        // instructions had nowhere to go. Widening was measured before it was adopted
        // (2026-09-17): `size_of::<Instr>()` is **unchanged at 80** — `Imm` is 64 bytes at
        // 16-byte alignment, so the second byte lands in padding `offset` already occupied — and
        // the full 288-file spec suite produced **byte-identical** output, because `Op` is an
        // internal tag that never reaches the wire. It also measured **7–9% FASTER** on the steady
        // loop (A/B/A/B, non-overlapping), and ⚠️⚠️ **that gain has no explained mechanism**, so it
        // is a T11 lead beside the unattributed ~5% regression and NOT a number to quote.
        //
        // 🔒 **A tag may now exceed `0xff`, so `op as u8` is a TRUNCATING cast.** Every site that
        // needs the discriminant uses `as u16`; the one site that must emit a single wire byte
        // (`wat::emit_op_with_immediates`' catch-all) converts fallibly and refuses rather than
        // truncating. `simple_sig`, `exec_numeric` and `exec_float` match on `u16`.
        #[repr(u16)]
        pub enum Op {
            $($w = $wv,)*
            $($i = $iv,)*
        }

        impl Op {
            /// Every op, wire and internal, in table order.
            ///
            /// Exists so a test can walk the **whole** enum. [`crate::features::op_feature`]
            /// ends in a catch-all, so an op that nobody gated does not fail the build — it
            /// silently becomes "WebAssembly 1.0, cannot be gated", which for a proposal
            /// instruction means UNREFUSABLE. Nothing but an enumeration can notice that.
            pub const ALL: &'static [Op] = &[$(Op::$w,)* $(Op::$i,)*];

            /// The op for a real **single-byte** opcode `b`, or `None` if `b` is not a
            /// defined single-byte op (prefix bytes `0xFB`–`0xFE` and the internal-tag
            /// ranges `0x16`–`0x17` / `0xD7`–`0xFA` return `None`).
            #[must_use]
            pub const fn from_u8(b: u8) -> Option<Op> {
                match b {
                    $($wv => Some(Op::$w),)*
                    _ => None,
                }
            }

            /// This op's WebAssembly **text-format** name (`i32.add`), or `""` for a family
            /// tag that has no text spelling of its own.
            #[must_use]
            pub const fn text_name(self) -> &'static str {
                match self {
                    $(Op::$w => $wn,)*
                    $(Op::$i => $in,)*
                }
            }

            /// The op a text-format instruction name denotes — the assembler's reverse map.
            /// Names that belong to a prefixed family (`0xFD` SIMD, `0xFE` atomics) are not
            /// here; those resolve through their own sub-opcode tables.
            #[must_use]
            pub fn from_text_name(name: &str) -> Option<Op> {
                match name {
                    $($wn if !$wn.is_empty() => Some(Op::$w),)*
                    $($in if !$in.is_empty() => Some(Op::$i),)*
                    _ => None,
                }
            }
        }
    };
}

define_ops! {
    wire {
        // Control + exception handling (both encodings) + typed-ref calls.
        Unreachable = 0x00 => "unreachable", Nop = 0x01 => "nop", Block = 0x02 => "block",
        Loop = 0x03 => "loop", If = 0x04 => "if", Else = 0x05 => "else",
        TryLegacy = 0x06 => "try", CatchLegacy = 0x07 => "catch", Throw = 0x08 => "throw",
        Rethrow = 0x09 => "rethrow", ThrowRef = 0x0a => "throw_ref",
        End = 0x0b => "end", Br = 0x0c => "br", BrIf = 0x0d => "br_if",
        BrTable = 0x0e => "br_table", Return = 0x0f => "return", Call = 0x10 => "call",
        CallIndirect = 0x11 => "call_indirect",
        // Tail calls (§2.4.8). `return_call` takes a funcidx like `call`; `return_call_indirect`
        // takes (typeidx, tableidx) like `call_indirect` — the immediates are identical to their
        // non-tail twins, only the frame discipline differs.
        ReturnCall = 0x12 => "return_call", ReturnCallIndirect = 0x13 => "return_call_indirect",
        CallRef = 0x14 => "call_ref",
        ReturnCallRef = 0x15 => "return_call_ref", Delegate = 0x18 => "delegate",
        CatchAll = 0x19 => "catch_all", TryTable = 0x1f => "try_table",
        // Parametric. `select` with an explicit result type assembles to `SelectT`, so the
        // typed form carries a sentinel name that no source text can spell.
        Drop = 0x1a => "drop", Select = 0x1b => "select", SelectT = 0x1c => "select.t",
        // Variable.
        LocalGet = 0x20 => "local.get", LocalSet = 0x21 => "local.set",
        LocalTee = 0x22 => "local.tee", GlobalGet = 0x23 => "global.get",
        GlobalSet = 0x24 => "global.set",
        // Table access.
        TableGet = 0x25 => "table.get", TableSet = 0x26 => "table.set",
        // Memory.
        I32Load = 0x28 => "i32.load", I64Load = 0x29 => "i64.load",
        F32Load = 0x2a => "f32.load", F64Load = 0x2b => "f64.load",
        I32Load8S = 0x2c => "i32.load8_s", I32Load8U = 0x2d => "i32.load8_u",
        I32Load16S = 0x2e => "i32.load16_s", I32Load16U = 0x2f => "i32.load16_u",
        I64Load8S = 0x30 => "i64.load8_s", I64Load8U = 0x31 => "i64.load8_u",
        I64Load16S = 0x32 => "i64.load16_s", I64Load16U = 0x33 => "i64.load16_u",
        I64Load32S = 0x34 => "i64.load32_s", I64Load32U = 0x35 => "i64.load32_u",
        I32Store = 0x36 => "i32.store", I64Store = 0x37 => "i64.store",
        F32Store = 0x38 => "f32.store", F64Store = 0x39 => "f64.store",
        I32Store8 = 0x3a => "i32.store8", I32Store16 = 0x3b => "i32.store16",
        I64Store8 = 0x3c => "i64.store8", I64Store16 = 0x3d => "i64.store16",
        I64Store32 = 0x3e => "i64.store32", MemorySize = 0x3f => "memory.size",
        MemoryGrow = 0x40 => "memory.grow",
        // Numeric constants.
        I32Const = 0x41 => "i32.const", I64Const = 0x42 => "i64.const",
        F32Const = 0x43 => "f32.const", F64Const = 0x44 => "f64.const",
        // Comparison — i32.
        I32Eqz = 0x45 => "i32.eqz", I32Eq = 0x46 => "i32.eq", I32Ne = 0x47 => "i32.ne",
        I32LtS = 0x48 => "i32.lt_s", I32LtU = 0x49 => "i32.lt_u", I32GtS = 0x4a => "i32.gt_s",
        I32GtU = 0x4b => "i32.gt_u", I32LeS = 0x4c => "i32.le_s", I32LeU = 0x4d => "i32.le_u",
        I32GeS = 0x4e => "i32.ge_s", I32GeU = 0x4f => "i32.ge_u",
        // Comparison — i64.
        I64Eqz = 0x50 => "i64.eqz", I64Eq = 0x51 => "i64.eq", I64Ne = 0x52 => "i64.ne",
        I64LtS = 0x53 => "i64.lt_s", I64LtU = 0x54 => "i64.lt_u", I64GtS = 0x55 => "i64.gt_s",
        I64GtU = 0x56 => "i64.gt_u", I64LeS = 0x57 => "i64.le_s", I64LeU = 0x58 => "i64.le_u",
        I64GeS = 0x59 => "i64.ge_s", I64GeU = 0x5a => "i64.ge_u",
        // Comparison — f32 / f64.
        F32Eq = 0x5b => "f32.eq", F32Ne = 0x5c => "f32.ne", F32Lt = 0x5d => "f32.lt",
        F32Gt = 0x5e => "f32.gt", F32Le = 0x5f => "f32.le", F32Ge = 0x60 => "f32.ge",
        F64Eq = 0x61 => "f64.eq", F64Ne = 0x62 => "f64.ne", F64Lt = 0x63 => "f64.lt",
        F64Gt = 0x64 => "f64.gt", F64Le = 0x65 => "f64.le", F64Ge = 0x66 => "f64.ge",
        // Numeric — i32.
        I32Clz = 0x67 => "i32.clz", I32Ctz = 0x68 => "i32.ctz", I32Popcnt = 0x69 => "i32.popcnt",
        I32Add = 0x6a => "i32.add", I32Sub = 0x6b => "i32.sub", I32Mul = 0x6c => "i32.mul",
        I32DivS = 0x6d => "i32.div_s", I32DivU = 0x6e => "i32.div_u",
        I32RemS = 0x6f => "i32.rem_s", I32RemU = 0x70 => "i32.rem_u",
        I32And = 0x71 => "i32.and", I32Or = 0x72 => "i32.or", I32Xor = 0x73 => "i32.xor",
        I32Shl = 0x74 => "i32.shl", I32ShrS = 0x75 => "i32.shr_s", I32ShrU = 0x76 => "i32.shr_u",
        I32Rotl = 0x77 => "i32.rotl", I32Rotr = 0x78 => "i32.rotr",
        // Numeric — i64.
        I64Clz = 0x79 => "i64.clz", I64Ctz = 0x7a => "i64.ctz", I64Popcnt = 0x7b => "i64.popcnt",
        I64Add = 0x7c => "i64.add", I64Sub = 0x7d => "i64.sub", I64Mul = 0x7e => "i64.mul",
        I64DivS = 0x7f => "i64.div_s", I64DivU = 0x80 => "i64.div_u",
        I64RemS = 0x81 => "i64.rem_s", I64RemU = 0x82 => "i64.rem_u",
        I64And = 0x83 => "i64.and", I64Or = 0x84 => "i64.or", I64Xor = 0x85 => "i64.xor",
        I64Shl = 0x86 => "i64.shl", I64ShrS = 0x87 => "i64.shr_s", I64ShrU = 0x88 => "i64.shr_u",
        I64Rotl = 0x89 => "i64.rotl", I64Rotr = 0x8a => "i64.rotr",
        // Numeric — f32.
        F32Abs = 0x8b => "f32.abs", F32Neg = 0x8c => "f32.neg", F32Ceil = 0x8d => "f32.ceil",
        F32Floor = 0x8e => "f32.floor", F32Trunc = 0x8f => "f32.trunc",
        F32Nearest = 0x90 => "f32.nearest", F32Sqrt = 0x91 => "f32.sqrt",
        F32Add = 0x92 => "f32.add", F32Sub = 0x93 => "f32.sub", F32Mul = 0x94 => "f32.mul",
        F32Div = 0x95 => "f32.div", F32Min = 0x96 => "f32.min", F32Max = 0x97 => "f32.max",
        F32Copysign = 0x98 => "f32.copysign",
        // Numeric — f64.
        F64Abs = 0x99 => "f64.abs", F64Neg = 0x9a => "f64.neg", F64Ceil = 0x9b => "f64.ceil",
        F64Floor = 0x9c => "f64.floor", F64Trunc = 0x9d => "f64.trunc",
        F64Nearest = 0x9e => "f64.nearest", F64Sqrt = 0x9f => "f64.sqrt",
        F64Add = 0xa0 => "f64.add", F64Sub = 0xa1 => "f64.sub", F64Mul = 0xa2 => "f64.mul",
        F64Div = 0xa3 => "f64.div", F64Min = 0xa4 => "f64.min", F64Max = 0xa5 => "f64.max",
        F64Copysign = 0xa6 => "f64.copysign",
        // Conversions.
        I32WrapI64 = 0xa7 => "i32.wrap_i64", I32TruncF32S = 0xa8 => "i32.trunc_f32_s",
        I32TruncF32U = 0xa9 => "i32.trunc_f32_u", I32TruncF64S = 0xaa => "i32.trunc_f64_s",
        I32TruncF64U = 0xab => "i32.trunc_f64_u", I64ExtendI32S = 0xac => "i64.extend_i32_s",
        I64ExtendI32U = 0xad => "i64.extend_i32_u", I64TruncF32S = 0xae => "i64.trunc_f32_s",
        I64TruncF32U = 0xaf => "i64.trunc_f32_u", I64TruncF64S = 0xb0 => "i64.trunc_f64_s",
        I64TruncF64U = 0xb1 => "i64.trunc_f64_u", F32ConvertI32S = 0xb2 => "f32.convert_i32_s",
        F32ConvertI32U = 0xb3 => "f32.convert_i32_u", F32ConvertI64S = 0xb4 => "f32.convert_i64_s",
        F32ConvertI64U = 0xb5 => "f32.convert_i64_u", F32DemoteF64 = 0xb6 => "f32.demote_f64",
        F64ConvertI32S = 0xb7 => "f64.convert_i32_s", F64ConvertI32U = 0xb8 => "f64.convert_i32_u",
        F64ConvertI64S = 0xb9 => "f64.convert_i64_s", F64ConvertI64U = 0xba => "f64.convert_i64_u",
        F64PromoteF32 = 0xbb => "f64.promote_f32", I32ReinterpretF32 = 0xbc => "i32.reinterpret_f32",
        I64ReinterpretF64 = 0xbd => "i64.reinterpret_f64",
        F32ReinterpretI32 = 0xbe => "f32.reinterpret_i32",
        F64ReinterpretI64 = 0xbf => "f64.reinterpret_i64",
        // Sign extension.
        I32Extend8S = 0xc0 => "i32.extend8_s", I32Extend16S = 0xc1 => "i32.extend16_s",
        I64Extend8S = 0xc2 => "i64.extend8_s", I64Extend16S = 0xc3 => "i64.extend16_s",
        I64Extend32S = 0xc4 => "i64.extend32_s",
        // Reference.
        RefNull = 0xd0 => "ref.null", RefIsNull = 0xd1 => "ref.is_null",
        RefFunc = 0xd2 => "ref.func", RefEq = 0xd3 => "ref.eq",
        RefAsNonNull = 0xd4 => "ref.as_non_null", BrOnNull = 0xd5 => "br_on_null",
        BrOnNonNull = 0xd6 => "br_on_non_null",
    }
    internal {
        // ⚠️⚠️ **EVERY TAG HERE IS >= 0x100, AND THAT IS THE POINT.** These are synthetic tags for
        // ops whose real encoding is a `0xFB`–`0xFE` prefix plus a sub-opcode; they are not wire
        // bytes and never were. While they lived *inside* the single-byte space they collided with
        // it, which is why `decode_body` needed a hand-maintained guard listing five disjoint byte
        // ranges — and why a raw `0xcd` byte was once accepted as `array.copy`. Above `0xff` the
        // collision is impossible by construction: `Op::from_u8` takes a `u8` and can only ever
        // return a WIRE op, so the guard is gone and cannot rot.
        // 🎓 `best-practices.md` §3A.2 — *a synthetic tag placed in a real encoding space
        // eventually means something else.* The fix is to stop placing it there.
        // Bulk memory (`0xFC 0x08..0x0b`) + the SIMD / atomic family tags. The two family
        // tags have no text name of their own — their members are named per sub-opcode.
        MemoryInit = 0x100 => "memory.init", DataDrop = 0x101 => "data.drop",
        MemoryCopy = 0x102 => "memory.copy", MemoryFill = 0x103 => "memory.fill",
        Simd = 0x104 => "", Atomic = 0x105 => "",
        // Table ops (`0xFC 0x0c..0x11`).
        TableInit = 0x106 => "table.init", ElemDrop = 0x107 => "elem.drop",
        TableCopy = 0x108 => "table.copy", TableGrow = 0x109 => "table.grow",
        TableSize = 0x10a => "table.size", TableFill = 0x10b => "table.fill",
        // GC array ops (`0xFB` prefix).
        ArrayNew = 0x10c => "array.new", ArrayNewDefault = 0x10d => "array.new_default",
        ArrayNewFixed = 0x10e => "array.new_fixed", ArrayGet = 0x10f => "array.get",
        ArrayGetS = 0x110 => "array.get_s", ArrayGetU = 0x111 => "array.get_u",
        ArraySet = 0x112 => "array.set", ArrayLen = 0x113 => "array.len",
        // GC array bulk ops (`0xFB 0x09/0x0a/0x10..0x13`). Added 2026-08-19: they were absent
        // from the table entirely, so `.wat` using them would not assemble and the binary form
        // had no opcode to decode — a gap that produced only SKIPS, never failures.
        ArrayNewData = 0x114 => "array.new_data", ArrayNewElem = 0x115 => "array.new_elem",
        ArrayFill = 0x116 => "array.fill", ArrayCopy = 0x117 => "array.copy",
        ArrayInitData = 0x118 => "array.init_data", ArrayInitElem = 0x119 => "array.init_elem",
        // GC casts (`0xFB` prefix).
        RefTest = 0x11a => "ref.test", RefCastOp = 0x11b => "ref.cast",
        // GC i31 / struct ops (`0xFB` prefix) + cast branches.
        RefI31 = 0x11c => "ref.i31", I31GetS = 0x11d => "i31.get_s", I31GetU = 0x11e => "i31.get_u",
        StructNew = 0x11f => "struct.new", StructNewDefault = 0x120 => "struct.new_default",
        StructGet = 0x121 => "struct.get", StructGetS = 0x122 => "struct.get_s",
        StructGetU = 0x123 => "struct.get_u", StructSet = 0x124 => "struct.set",
        BrOnCast = 0x125 => "br_on_cast", BrOnCastFail = 0x126 => "br_on_cast_fail",
        // The externref bridge (`0xFB 0x1a/0x1b`). ⚠️ Their internal tags are `0x16`/`0x17`
        // rather than the usual `0xd7..` block because that block is full and the two bytes
        // either side of it (`0xfb`, `0xfc`) are *prefix* bytes — tagging with one of those
        // would force `decode_body`'s internal-tag guard to reject the prefix it must accept.
        // `0x16`/`0x17` are unassigned in the single-byte space, and the guard covers them.
        AnyConvertExtern = 0x127 => "any.convert_extern",
        ExternConvertAny = 0x128 => "extern.convert_any",
        // Wide arithmetic (`0xFC 0x13..0x16`): 128-bit add/sub over a pair of i64 halves, and
        // the full 128-bit product of two i64s. Each returns TWO i64s, low half first.
        //
        // ⚠️⚠️ **THESE FOUR TAGS EXHAUST THE `Op` SPACE.** `Op` is `#[repr(u8)]`, and with
        // `0x1d`/`0x1e`/`0x27`/`0xff` taken there are **zero** unassigned bytes left: everything
        // else is either a real single-byte opcode, a `0xFB`–`0xFE` prefix, or an internal tag.
        // The next proposal that adds instructions — custom-descriptors needs at least eight
        // `*desc*` ops — **cannot be tagged this way at all**, and has to either widen `Op` to
        // `u16` (which moves `Instr`, whose size is pinned by `instr_is_sixteen_bytes`) or adopt
        // the FAMILY pattern `Simd`/`Atomic` already use: one tag, the sub-opcode in the
        // immediate. Recorded here rather than left to be discovered mid-track.
        I64Add128 = 0x129 => "i64.add128", I64Sub128 = 0x12a => "i64.sub128",
        I64MulWideS = 0x12b => "i64.mul_wide_s", I64MulWideU = 0x12c => "i64.mul_wide_u",
        // Saturating (non-trapping) float→int truncation — real wire form `0xFC 0x00`–`0x07`.
        //
        // 🔴 **These were WIRE entries at `0xc5`–`0xcc` until 2026-09-17, and that was an
        // accept-invalid AND a wire divergence.** `0xc5`–`0xcc` are unassigned single-byte opcodes:
        // wasmrt decoded a raw `0xc5` byte as `i32.trunc_sat_f32_s` (wasmtime: *"illegal opcode:
        // 0xc5"*), and — worse — the assembler EMITTED that byte, so **every module wasmrt
        // assembled containing a saturating truncation was not WebAssembly**. The comment that
        // stood here said the raw forms were accepted "mirroring the wazmrt oracle"; the oracle
        // retired on 2026-08-11 and the deviation outlived its reason by five weeks.
        // 🎓 Our decoder and our assembler agreed with each other, so no round trip could see it
        // (`best-practices.md` §3.8b) — `wasmtime compile` on our output found it in one command.
        I32TruncSatF32S = 0x12d => "i32.trunc_sat_f32_s", I32TruncSatF32U = 0x12e => "i32.trunc_sat_f32_u",
        I32TruncSatF64S = 0x12f => "i32.trunc_sat_f64_s", I32TruncSatF64U = 0x130 => "i32.trunc_sat_f64_u",
        I64TruncSatF32S = 0x131 => "i64.trunc_sat_f32_s", I64TruncSatF32U = 0x132 => "i64.trunc_sat_f32_u",
        I64TruncSatF64S = 0x133 => "i64.trunc_sat_f64_s", I64TruncSatF64U = 0x134 => "i64.trunc_sat_f64_u",
        // custom-descriptors (`0xFB 0x20..0x26`, track D3/D4). `ref.cast_desc_eq`'s two encodings
        // (`0x23` non-null, `0x24` nullable) share one tag, as `ref.cast`'s do: the nullability rides
        // in the `RefType` immediate.
        StructNewDesc = 0x135 => "struct.new_desc", StructNewDefaultDesc = 0x136 => "struct.new_default_desc",
        RefGetDesc = 0x137 => "ref.get_desc", RefCastDescEq = 0x138 => "ref.cast_desc_eq",
        BrOnCastDescEq = 0x139 => "br_on_cast_desc_eq", BrOnCastDescEqFail = 0x13a => "br_on_cast_desc_eq_fail",
    }
}

/// A GC heap type: an abstract head or a concrete type index (the operand of
/// `ref.null` / `ref.test` / `ref.cast` / `br_on_cast`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeapType {
    Func,
    Extern,
    Any,
    Eq,
    I31,
    Struct,
    Array,
    None,
    NoFunc,
    NoExtern,
    Exn,
    /// `noexn` — the bottom of the exception hierarchy (EH).
    NoExn,
    /// A concrete type index.
    Concrete(u32),
    /// `(exact $t)` — EXACTLY type `$t`, never a subtype (custom-descriptors). A separate variant rather
    /// than a flag on `Concrete`, so that every `match` on a heap type had to decide what exactness
    /// means for it: added 2026-09-19, and the compiler listed each site.
    Exact(u32),
}

/// A reference type: a heap type plus nullability (`(ref null? ht)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefType {
    pub nullable: bool,
    pub heap: HeapType,
}

/// A block signature (§5.3.6): empty, a single value type, or a type index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockType {
    Empty,
    Value(ValType),
    TypeIndex(u32),
    /// A single result of **concrete** reference type — `(ref null? $t)`, spelled long-form
    /// as `0x63`/`0x64` followed by a heap type.
    ///
    /// It cannot collapse into [`BlockType::Value`] here: a concrete `ValType` carries its
    /// family head (func/struct/array), and only the module's type section says which one
    /// `$t` is. `decode_body` has no module context by design, so the index travels
    /// unresolved and the validator — which does hold the module — maps it.
    ConcreteRef { nullable: bool, type_index: u32 },
    /// The same, EXACT: `(ref null? (exact $t))` (custom-descriptors). Its own variant for the reason
    /// `HeapType::Exact` is — so every consumer had to be told what it means.
    ExactRef { nullable: bool, type_index: u32 },
}

/// A load/store memory-immediate. `memory` is the target memory index (multi-memory):
/// the alignment's bit 6 flags an explicit index that follows. `offset` is `u64` — the
/// memory64 proposal widens the static offset for a 64-bit memory (a 32-bit memory still
/// requires it to fit in `u32`, enforced by the validator).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemArg {
    /// The alignment EXPONENT: below `0x40`, the decoder refuses a flags field past `0x7f` and takes
    /// out bit 6. A `u8` since 4.0.0 (W5, item 7): it was a `u32`, which made `MemArg` 24 bytes and so
    /// `Imm` bigger.
    pub alignment: u8,
    pub offset: u64,
    pub memory: u32,
    /// The flags carried bit `0x40`, "a memory index follows" (multi-memory). 🆕 3.0.0 (review I1,
    /// sibling B): `memory` cannot tell an explicit index 0 from none, and without multi-memory the
    /// bit itself is malformed ("malformed memop: reserved flags bits set", as wasmtime says).
    pub memory_flag: bool,
}

/// A `br_table` target list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrTable {
    pub labels: Vec<u32>,
    pub default: u32,
}

/// A `call_indirect` immediate: a type index and a table index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallIndirect {
    pub type_index: u32,
    pub table: u32,
    /// The table index was encoded in more than one byte. WebAssembly 1.0's form is a single
    /// zero byte, so an overlong one needs reference-types (gated by the validator).
    pub overlong: bool,
    /// Byte offset of the table index's first byte within the body. 🆕 3.0.0 (review I1): without
    /// reference-types that byte must be `0x00`, and wasmtime reports a refusal AT it ("zero byte
    /// expected"), six bytes past the opcode when the type index is a padded LEB.
    pub table_at: u32,
}

/// The four `try_table` catch-clause kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatchKind {
    Catch,
    CatchRef,
    CatchAll,
    CatchAllRef,
}

/// A `try_table` catch clause. On a thrown exception whose tag matches (or `catch_all`),
/// control branches to `label` with the exception's values pushed — plus the `exnref`
/// itself for the `_ref` variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Catch {
    pub kind: CatchKind,
    pub tag: u32,
    pub label: u32,
}

/// A `try_table` immediate: a block type plus its catch clauses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryTable {
    pub block_type: BlockType,
    pub catches: Vec<Catch>,
}

/// A decoded `0xFD` (v128 SIMD) instruction. `sub` is the 0xFD sub-opcode; `mem` is set
/// for loads/stores, `lane` for lane ops, `bytes` for `v128.const` (and the 16 lane
/// indices of `i8x16.shuffle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Simd {
    pub sub: u32,
    pub mem: MemArg,
    pub lane: u8,
    pub bytes: u128,
}

/// A decoded `0xFE` atomic instruction. `sub` is the 0xFE sub-opcode; `mem` is the
/// memarg every atomic memory op carries (`atomic.fence` has none, so `mem` is ignored).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Atomic {
    pub sub: u32,
    pub mem: MemArg,
}

/// A `br_on_cast` / `br_on_cast_fail` immediate: a label and the source and destination types
/// ([`Imm::BrCast`]; its own struct since 4.0.0, boxed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrCast {
    pub label: u32,
    pub src: RefType,
    pub dst: RefType,
}

/// A decoded instruction immediate.
///
/// 🔁 **4.0.0 (W5, item 7): 24 bytes, down from 48, so [`Instr`] is 40, down from 64.** Every payload
/// fits in 16 bytes. The large and rare ones are boxed: a SIMD or atomic op, a `br_table`'s labels, a
/// `try_table`'s clauses, a cast branch. A typed `select`'s types are a boxed slice. One SIMD's
/// `v128.const` alone (a `u128`) had made the whole enum 16-byte aligned. A test pins both sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imm {
    None,
    BlockType(BlockType),
    Label(u32),
    BrTable(Box<BrTable>),
    Func(u32),
    CallIndirect(CallIndirect),
    Local(u32),
    Global(u32),
    Table(u32),
    /// `elem.drop` — a passive element-segment index.
    Elem(u32),
    /// `data.drop` — a data-segment index.
    Data(u32),
    /// `table.init` — element-segment index + destination table index.
    TableInit { elem: u32, table: u32 },
    /// `table.copy` — destination + source table indices.
    TableCopy { dst: u32, src: u32 },
    Mem(MemArg),
    /// Reserved byte of `memory.size` / `memory.grow` (the memory index, 0).
    MemReserved(u8),
    /// Memory index of `memory.size` / `memory.grow` / `memory.fill` (multi-memory).
    MemIndex(u32),
    /// `memory.copy` — destination + source memory indices (multi-memory).
    MemCopy { dst: u32, src: u32 },
    /// `memory.init` — a data-segment index + the target memory index.
    MemInit { data: u32, mem: u32 },
    I32(i32),
    I64(i64),
    /// Raw little-endian bit pattern (`f32.const`).
    F32(u32),
    /// Raw little-endian bit pattern (`f64.const`).
    F64(u64),
    /// Result types of a typed `select` (`0x1c`).
    /// A typed `select`'s result types. Each is a VALUE type — only [`BlockType::Value`],
    /// [`BlockType::ConcreteRef`] or [`BlockType::ExactRef`] — held as a `BlockType` because
    /// a concrete `(ref $t)` must travel unresolved exactly as a block result does (see there).
    SelectTypes(Box<[BlockType]>),
    /// Heap type of `ref.null` (`0xd0`).
    RefType(HeapType),
    /// A GC type index (`struct.new` / `array.new` / `array.get` / …).
    GcType(u32),
    /// A GC struct type index + field index.
    GcField { type_index: u32, field: u32 },
    /// A GC array type index + element count (`array.new_fixed`).
    GcTypeN { type_index: u32, n: u32 },
    /// A GC array type index + a data/element **segment** index
    /// (`array.new_data` / `array.new_elem` / `array.init_data` / `array.init_elem`).
    ///
    /// Deliberately its own variant rather than reusing [`Imm::GcTypeN`]: that one carries a
    /// *count* and this one a *segment index*, and two fields of the same width meaning
    /// different things is how a shared shape hides a distinction.
    GcTypeSeg { type_index: u32, seg: u32 },
    /// `array.copy` — destination and source array type indices.
    GcArrayCopy { dst: u32, src: u32 },
    /// A GC cast target reference type (`ref.test` / `ref.cast`).
    RefCast(RefType),
    /// A GC cast-branch (`br_on_cast` / `br_on_cast_fail`): a label + source & dest types.
    BrCast(Box<BrCast>),
    /// `throw` / legacy `catch` — an exception tag index.
    Tag(u32),
    /// `try_table` — a block type + its catch clauses.
    TryTable(Box<TryTable>),
    /// A `0xFD` SIMD op.
    Simd(Box<Simd>),
    /// A `0xFE` atomic op.
    Atomic(Box<Atomic>),
}

/// A decoded instruction: an opcode, its immediate, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instr {
    pub op: Op,
    /// Byte offset of this instruction **within its function body**, for trap backtraces.
    ///
    /// `Imm` is 24 bytes at 8-byte alignment (4.0.0; it was 48, and 64 before 3.0.0). This `u32`, the
    /// `u16` opcode and the two one-byte fields below fill the 8 bytes after it exactly, so `Instr` is
    /// 32 (it was 64) — a power of two, as 64 was. A test pins both sizes.
    ///
    /// Relative to the body, not absolute: `Code::body_offset` carries the body's own position, and
    /// keeping this relative means it cannot overflow on a module whose sections are large.
    pub offset: u32,
    /// How far this instruction's **first immediate byte** is past its first byte — the opcode, and a
    /// prefixed op's sub-opcode (a LEB of at most 5 bytes), so at most 6. [`Instr::imm_at`] is the
    /// offset itself. 🆕 3.0.0 (review I1): a refusal about one immediate byte reports THAT byte, as
    /// wasmtime does (`memory.size`'s index, a memarg's flags), not the instruction's start.
    /// 🔁 4.0.0 (W5, item 7): a delta, not the `u32` offset `imm_at`.
    pub imm_delta: u8,
    /// How many bytes the immediates take, saturating at 255 (so an overlong one-byte immediate is
    /// visible: only "is it 1" is asked). 🔁 4.0.0 (W5, item 7): a `u8`, was a `u32`.
    pub imm_len: u8,
    pub imm: Imm,
}

impl Instr {
    /// Byte offset of this instruction's first immediate byte within its body (see
    /// [`Instr::imm_delta`]).
    #[must_use]
    pub fn imm_at(&self) -> u32 {
        self.offset.saturating_add(u32::from(self.imm_delta))
    }
}

/// An instruction's immediate span: how far its immediates start past `at`, and how many bytes they
/// take (saturating; see [`Instr::imm_len`]). `imm_at` and `end` are offsets within the body.
fn imm_span(at: u32, imm_at: usize, end: usize) -> (u8, u8) {
    let imm_at = u32::try_from(imm_at).unwrap_or(u32::MAX);
    let end = u32::try_from(end).unwrap_or(u32::MAX);
    let delta = u8::try_from(imm_at.saturating_sub(at)).unwrap_or(u8::MAX);
    let len = u8::try_from(end.saturating_sub(imm_at)).unwrap_or(u8::MAX);
    (delta, len)
}

/// The immediate shape a SINGLE-BYTE wire opcode carries (see [`immediate_kind`]). Every prefixed
/// op decodes in its own arm, so the kinds only prefixed ops take (element/data segments, the GC
/// immediates, casts) are not here: they were, until the `u16` repartition left them unconstructed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImmKind {
    None,
    BlockType,
    Label,
    BrTable,
    Func,
    CallIndirect,
    Local,
    Global,
    Table,
    Mem,
    MemIndex,
    I32c,
    I64c,
    F32c,
    F64c,
    SelectTypes,
    RefType,
    Tag,
    TryTable,
    Unsupported,
}

/// Classify a **wire** opcode's immediate by its binary byte (§5.4).
///
/// 🔒 **WIRE BYTES ONLY.** Every prefixed op (`0xFB`–`0xFE` + sub-opcode) is decoded by its own
/// arm in [`decode_body`] and never reaches here. This table used to carry entries for the
/// *internal tags* as well — `0xe3` for `table.grow`, `0xd7` for `memory.init`, `0x45..=0xcc`
/// covering the saturating truncations — because those tags sat inside the byte space. They do
/// not any more (all are `>= 0x100`), so those entries described bytes that are not opcodes, and
/// a raw `0xe3` byte was read as *"table op, now consume a table index"*: the decoder ran off the
/// end and answered `UnexpectedEof` instead of `UnsupportedOpcode` — the right refusal with the
/// wrong reason, which is the §5.6b failure mode.
fn immediate_kind(b: u8) -> ImmKind {
    match b {
        0x02 | 0x03 | 0x04 | 0x06 => ImmKind::BlockType, // block/loop/if + legacy `try`
        0x08 | 0x07 => ImmKind::Tag,                     // throw / legacy `catch`
        0x0a => ImmKind::None,                           // throw_ref
        0x19 => ImmKind::None,                           // legacy `catch_all`
        0x1f => ImmKind::TryTable,                       // try_table
        0x0c | 0x0d | 0x09 | 0x18 => ImmKind::Label,     // br/br_if + legacy rethrow/delegate
        0x0e => ImmKind::BrTable,
        0x10 | 0x12 => ImmKind::Func, // call / return_call (imm = func index)
        0x11 | 0x13 => ImmKind::CallIndirect, // call_indirect / return_call_indirect
        0x14 | 0x15 => ImmKind::Func, // call_ref / return_call_ref (imm = type index)
        0xd5 | 0xd6 => ImmKind::Label, // br_on_null / br_on_non_null
        0x20..=0x22 => ImmKind::Local,
        0x23 | 0x24 => ImmKind::Global,
        0x25 | 0x26 => ImmKind::Table, // table.get / table.set
        0x28..=0x3e => ImmKind::Mem,
        0x3f | 0x40 => ImmKind::MemIndex, // memory.size / memory.grow
        0x41 => ImmKind::I32c,
        0x42 => ImmKind::I64c,
        0x43 => ImmKind::F32c,
        0x44 => ImmKind::F64c,
        0x1c => ImmKind::SelectTypes,
        0xd0 => ImmKind::RefType, // ref.null <heaptype>
        0xd2 => ImmKind::Func,    // ref.func <funcidx>
        // The single-byte numeric/comparison/conversion block, none of which take an immediate.
        // ⚠️ Ends at `0xc4` (`i64.extend32_s`). It read `0xc5..=0xcc` until 2026-09-17, which is
        // how a raw saturating-truncation byte became executable.
        0x00 | 0x01 | 0x05 | 0x0b | 0x0f | 0x1a | 0x1b | 0xd1 | 0xd3 | 0xd4 | 0x45..=0xc4 => {
            ImmKind::None
        }
        _ => ImmKind::Unsupported,
    }
}

/// Lanes addressable by an extract/replace/lane-load-store lane immediate. Not a lane op → 255 (never
/// rejects).
///
/// An out-of-range lane is INVALID, not malformed (W5, 2026-11-25): the spec asserts it with
/// `assert_invalid` ("invalid lane index", 40 times in `simd_lane.wast`), and wasmparser refuses it in
/// its validator — for `i8x16.shuffle` only after popping both operands. It was refused here, at decode,
/// from T2 on: the right verdict at the wrong stage, and for a shuffle at the wrong instant.
pub(crate) fn simd_lane_count(sub: u32) -> u8 {
    match sub {
        0x15 | 0x16 | 0x17 | 0x54 | 0x58 => 16,
        0x18 | 0x19 | 0x1a | 0x55 | 0x59 => 8,
        0x1b | 0x1c | 0x1f | 0x20 | 0x56 | 0x5a => 4,
        0x1d | 0x1e | 0x21 | 0x22 | 0x57 | 0x5b => 2,
        _ => 255,
    }
}

/// The natural alignment of a scalar memory access, **as a log2 exponent** (the form the
/// memarg carries): 0 for 8-bit, 1 for 16-bit, 2 for 32-bit, 3 for 64-bit. The validator
/// rejects a memarg whose alignment exceeds this (§6.5.8); the assembler defaults a missing
/// `align=` to it. See [`simd_natural_align_log2`] / [`atomic_natural_align_log2`] for the
/// `0xFD` / `0xFE` families.
#[must_use]
pub fn natural_align_log2(op: Op) -> u32 {
    match op {
        Op::I32Load8S
        | Op::I32Load8U
        | Op::I64Load8S
        | Op::I64Load8U
        | Op::I32Store8
        | Op::I64Store8 => 0,
        Op::I32Load16S
        | Op::I32Load16U
        | Op::I64Load16S
        | Op::I64Load16U
        | Op::I32Store16
        | Op::I64Store16 => 1,
        Op::I32Load
        | Op::F32Load
        | Op::I32Store
        | Op::F32Store
        | Op::I64Load32S
        | Op::I64Load32U
        | Op::I64Store32 => 2,
        Op::I64Load | Op::F64Load | Op::I64Store | Op::F64Store => 3,
        _ => 0,
    }
}

/// The natural alignment (log2 bytes) of a `0xFD` SIMD memory access. As with the scalar
/// table this is a **maximum** the validator enforces (§6.5.8), and the assembler's default.
#[must_use]
pub fn simd_natural_align_log2(sub: u32) -> u32 {
    match sub {
        0x07 | 0x54 | 0x58 => 0, // 1-byte: load8_splat, load8_lane, store8_lane
        0x08 | 0x55 | 0x59 => 1, // 2-byte
        0x09 | 0x5c | 0x56 | 0x5a => 2, // 4-byte: load32_splat/zero/lane, store32_lane
        0x01..=0x06 | 0x0a | 0x5d | 0x57 | 0x5b => 3, // 8-byte: loadMxN, load64_splat/zero/lane
        _ => 4,                  // 16-byte: v128.load / v128.store
    }
}

/// Does this `0xFD` sub-opcode carry a memarg (i.e. touch linear memory)? The `Simd`
/// immediate always has a `mem` field (defaulted), so its presence cannot distinguish these.
/// Kept beside `decode_simd`, whose match is the authority, so the two can't drift.
#[must_use]
pub fn simd_is_memory_op(sub: u32) -> bool {
    matches!(sub, 0x00..=0x0b | 0x5c | 0x5d | 0x54..=0x5b)
}

/// The **required** alignment (log2 bytes) of a `0xFE` atomic op. Atomics must be naturally
/// aligned, so unlike the scalar/SIMD tables this is the exact value the validator enforces
/// — any other alignment is invalid, not merely over-aligned. The access width rides in the
/// sub-opcode (`…8`→1 byte, `…16`→2, `…32`→4, else the full type width). `atomic.fence`
/// (0x03) has no memarg and returns 0.
#[must_use]
pub fn atomic_natural_align_log2(sub: u32) -> u32 {
    match sub {
        0x00 | 0x01 => 2, // notify, wait32
        0x02 => 3,        // wait64
        0x03 => 0,        // fence (no memarg)
        0x10 | 0x17 => 2, // i32.atomic.load / store
        0x11 | 0x18 => 3, // i64.atomic.load / store
        0x12 | 0x19 => 0, // i32 …8
        0x13 | 0x1a => 1, // i32 …16
        0x14 | 0x1b => 0, // i64 …8
        0x15 | 0x1c => 1, // i64 …16
        0x16 | 0x1d => 2, // i64 …32
        // rmw + cmpxchg: groups of 7, laid out
        // [i32.full, i64.full, i32.8, i32.16, i64.8, i64.16, i64.32] from 0x1e.
        0x1e..=0x4e => match (sub - 0x1e) % 7 {
            0 => 2, // i32 full (4 bytes)
            1 => 3, // i64 full (8)
            2 => 0, // i32.8    (1)
            3 => 1, // i32.16   (2)
            4 => 0, // i64.8    (1)
            5 => 1, // i64.16   (2)
            _ => 2, // i64.32   (4)
        },
        _ => 0,
    }
}

/// Highest `0xFD` sub-opcode wasmrt decodes — the tail of the relaxed-SIMD range.
const MAX_SIMD_SUB: u32 = 0x113;

/// The holes below [`MAX_SIMD_SUB`]: sub-opcodes inside the range that no proposal assigns.
///
/// 🔬 Not read off a table — MEASURED. Every sub-opcode in `0x00..=0x113` was handed to wasmrt and
/// to wasm-tools 1.259 as a one-instruction body, and these 20 are exactly the values wasm-tools
/// answers with "unknown 0xfd subopcode" (`cmem/best-practices.md` §1.8: sweep the space, do not
/// read the table). A ceiling check alone let all 20 decode.
const UNASSIGNED_SIMD: [u32; 20] = [
    0x9a, 0xa2, 0xa5, 0xa6, 0xaf, 0xb0, 0xb2, 0xb3, 0xb4, 0xbb, 0xc2, 0xc5, 0xc6, 0xcf, 0xd0, 0xd2,
    0xd3, 0xd4, 0xe2, 0xee,
];

/// Highest `0xFE` atomic sub-opcode wasmrt decodes (`i64.atomic.rmw32.cmpxchg_u`).
const MAX_ATOMIC_SUB: u32 = 0x4e;

/// Decode a block type (§5.3.6): `0x40` (empty), a value type, or a non-negative s33 type index.
fn read_block_type(r: &mut Reader) -> DecodeResult<BlockType> {
    let v = r.read_var_s33()?;
    if v >= 0 {
        // No range check: `read_var_s33` sign-extends bit 32, so a NON-NEGATIVE result is at most
        // `u32::MAX` by construction. The `v > u32::MAX` guard that used to sit here could not
        // fire, and a branch that cannot fire is decoration that reads like a defence (§4.14).
        return Ok(BlockType::TypeIndex(v as u32));
    }
    if v == -64 {
        return Ok(BlockType::Empty);
    }
    read_value_type_from(r, v)
}

/// A VALUE TYPE as the binary spells it (§5.3.4–5), whose first byte has already been read as the
/// negative s33 `v`: a numeric/vector type, an abstract heap-type SHORTHAND — which is always
/// **nullable** (`0x70` is `(ref null func)`) — or the long forms `0x63 ht` / `0x64 ht`.
///
/// 🔒 **The one reader for a value type inside a function body** — block types and typed `select`
/// both come here. Each had its own table until 2026-09-19, and the two had drifted apart in
/// opposite directions: both ACCEPTED wasmrt's internal non-null tags (`0x54`–`0x68`) as if they
/// were wire bytes — no binary spells `(ref any)` as one byte; §5.3.5 has only `0x64 ht` — and the
/// block-type table REFUSED three valid shorthands (`0x72`/`0x73`/`0x74`, the hierarchy bottoms)
/// because nobody had listed them. The shorthands now come from [`abstract_heap_type`], the same
/// table [`read_heap_type`] uses, so the two cannot disagree about which bytes are heap types.
///
/// A concrete `$t` travels unresolved as [`BlockType::ConcreteRef`]/[`BlockType::ExactRef`]:
/// `decode_body` has no module context, and only the type section says which family `$t` is.
fn read_value_type_from(r: &mut Reader, v: i64) -> DecodeResult<BlockType> {
    Ok(match v {
        -1 => BlockType::Value(ValType::I32),
        -2 => BlockType::Value(ValType::I64),
        -3 => BlockType::Value(ValType::F32),
        -4 => BlockType::Value(ValType::F64),
        -5 => BlockType::Value(ValType::V128),
        // `0x63` (-29) nullable / `0x64` (-28) non-null, then a heap type.
        -29 | -28 => {
            let nullable = v == -29;
            match read_heap_type(r)? {
                HeapType::Concrete(type_index) => BlockType::ConcreteRef {
                    nullable,
                    type_index,
                },
                HeapType::Exact(type_index) => BlockType::ExactRef {
                    nullable,
                    type_index,
                },
                ht => BlockType::Value(abstract_heap_val_type(ht, nullable)),
            }
        }
        // ⚠️ The exact prefix `0x62` (-30) is NOT here: it prefixes a heap type and cannot stand
        // alone as a value type (wasm-tools: "unexpected exact type").
        _ => match abstract_heap_type(v) {
            Some(ht) => BlockType::Value(abstract_heap_val_type(ht, true)),
            // "invalid value type", as wasmtime says (review P3: this said "unsupported instruction opcode")
            None => return Err(DecodeError::BadValType),
        },
    })
}

/// The value type of an abstract heap type at a given nullability — the long-form
/// `0x63`/`0x64` spelling of what the one-byte shorthands already encode.
fn abstract_heap_val_type(ht: HeapType, nullable: bool) -> ValType {
    let (n, nn) = match ht {
        // `nofunc`/`noextern`/`none` are bottoms of their families; the port models each
        // as its family head, exactly as `module::read_heap_type_ref` does.
        HeapType::Func => (ValType::FUNCREF, ValType::FUNCREF_NN),
        HeapType::Extern => (ValType::EXTERNREF, ValType::EXTERNREF_NN),
        HeapType::NoFunc => (ValType::NULLFUNCREF, ValType::NULLFUNCREF_NN),
        HeapType::NoExtern => (ValType::NULLEXTERNREF, ValType::NULLEXTERNREF_NN),
        HeapType::NoExn => (ValType::NULLEXNREF, ValType::NULLEXNREF_NN),
        HeapType::Any => (ValType::ANYREF, ValType::ANYREF_NN),
        HeapType::Eq => (ValType::EQREF, ValType::EQREF_NN),
        HeapType::I31 => (ValType::I31REF, ValType::I31REF_NN),
        HeapType::Struct => (ValType::STRUCTREF, ValType::STRUCTREF_NN),
        HeapType::Array => (ValType::ARRAYREF, ValType::ARRAYREF_NN),
        HeapType::Exn => (ValType::EXNREF, ValType::EXNREF_NN),
        HeapType::None => (ValType::NULLREF, ValType::NULLREF_NN),
        // Unreachable: the callers split the concrete forms off first.
        HeapType::Concrete(_) | HeapType::Exact(_) => (ValType::ANYREF, ValType::ANYREF_NN),
    };
    if nullable { n } else { nn }
}

/// Read a heap type (§ GC binary format): a non-negative `s33` is a concrete type index;
/// negative values are the abstract heap-type codes. Public because the validator reads it
/// from a `ref.null` constant expression.
///
/// 🔒 **The one reader of a heap type** — casts, `ref.null`, `br_on_cast`, long-form block types, AND
/// (since 2026-09-19) every value type's `0x63`/`0x64 ht`, which had its own copy in `module.rs`. The
/// exact prefix (custom-descriptors: `0x62 x:typeidx`) therefore exists in one place.
pub fn read_heap_type(r: &mut Reader) -> DecodeResult<HeapType> {
    let v = r.read_var_s33()?;
    if v >= 0 {
        if v > i64::from(crate::limits::TYPE_INDEX) {
            return Err(type_index_too_large(r));
        }
        if v > i64::from(ValType::MAX_CONCRETE_INDEX) {
            // ⚠️ Enforced HERE, not left to the type-count bound: `ValType` packs the index in 27
            // bits and `concrete_ref` MASKS, so an over-range index would truncate to a smaller,
            // VALID one — type confusion. The two bounds stopped being the same constraint when
            // exactness took bit 27.
            return Err(DecodeError::IndexOutOfRange);
        }
        return Ok(HeapType::Concrete(v as u32));
    }
    // `0x62` — the exact prefix — reads as the s33 `-30`.
    if v == -0x1e {
        // An exact index past `limits::TYPE_INDEX` is NOT given wasmparser's words: it words it by place
        // ("type index too large" at the value type, "implementation limit: type index too large" in
        // `ref.test`, "unknown type N" in `ref.null`), which this one reader cannot see (divergences.md).
        let ti = r.read_var_u32()?;
        if ti > ValType::MAX_CONCRETE_INDEX {
            return Err(DecodeError::IndexOutOfRange);
        }
        return Ok(HeapType::Exact(ti));
    }
    abstract_heap_type(v).ok_or(DecodeError::BadHeapType)
}

/// A type index just read is past [`crate::limits::TYPE_INDEX`]: wasmparser's words, at the byte after the
/// index (where its reader stands when it packs the index).
pub(crate) fn type_index_too_large(r: &Reader) -> DecodeError {
    crate::reader::note_decode_at(r.abs_pos());
    DecodeError::MalformedFlag("type index greater than implementation limits")
}

/// The abstract heap type a negative s33 encodes, if any — THE table of abstract heap-type codes,
/// shared by [`read_heap_type`] and the value-type shorthands in [`read_value_type_from`].
fn abstract_heap_type(v: i64) -> Option<HeapType> {
    Some(match v {
        -0x10 => HeapType::Func,
        -0x11 => HeapType::Extern,
        -0x12 => HeapType::Any,
        -0x13 => HeapType::Eq,
        -0x14 => HeapType::I31,
        -0x15 => HeapType::Struct,
        -0x16 => HeapType::Array,
        -0x0f => HeapType::None,
        -0x0d => HeapType::NoFunc,
        -0x0e => HeapType::NoExtern,
        -0x0c => HeapType::NoExn,
        -0x17 => HeapType::Exn,
        _ => return None,
    })
}

/// The immediates of an `0xFB` / `0xFC` op, read in wasmrt's own representation. `nullable` is the
/// encoding's: `ref.test` / `ref.cast` / `ref.cast_desc_eq` have a `null` form, and wasmrt keeps one
/// op per pair with the nullability in the [`RefType`] immediate.
fn read_prefixed_immediate(r: &mut Reader, op: Op, nullable: bool) -> DecodeResult<Imm> {
    Ok(match op {
        // GC: a type index.
        Op::StructNew
        | Op::StructNewDefault
        | Op::ArrayNew
        | Op::ArrayNewDefault
        | Op::ArrayGet
        | Op::ArrayGetS
        | Op::ArrayGetU
        | Op::ArraySet
        | Op::ArrayFill
        | Op::StructNewDesc
        | Op::StructNewDefaultDesc
        | Op::RefGetDesc => Imm::GcType(r.read_var_u32()?),
        Op::StructGet | Op::StructGetS | Op::StructGetU | Op::StructSet => read_gc_field(r)?,
        Op::ArrayNewFixed => Imm::GcTypeN { type_index: r.read_var_u32()?, n: r.read_var_u32()? },
        Op::ArrayNewData | Op::ArrayNewElem | Op::ArrayInitData | Op::ArrayInitElem => {
            Imm::GcTypeSeg { type_index: r.read_var_u32()?, seg: r.read_var_u32()? }
        }
        Op::ArrayCopy => Imm::GcArrayCopy { dst: r.read_var_u32()?, src: r.read_var_u32()? },
        // The externref bridge. An `externref` is a WRAPPER: `extern.convert_any` boxes an internal
        // reference, `any.convert_extern` unboxes one, and null maps to null both ways (§4.4.7.3).
        // The wrapper bit lives in `Value`'s high half — see `interp::EXTERN_TAG` / `HOST_TAG`.
        Op::ArrayLen
        | Op::AnyConvertExtern
        | Op::ExternConvertAny
        | Op::RefI31
        | Op::I31GetS
        | Op::I31GetU => Imm::None,
        Op::RefTest | Op::RefCastOp | Op::RefCastDescEq => {
            Imm::RefCast(RefType { nullable, heap: read_heap_type(r)? })
        }
        Op::BrOnCast | Op::BrOnCastFail | Op::BrOnCastDescEq | Op::BrOnCastDescEqFail => read_br_cast(r)?,
        // 0xFC: saturating truncation and wide arithmetic take no immediate.
        Op::I32TruncSatF32S
        | Op::I32TruncSatF32U
        | Op::I32TruncSatF64S
        | Op::I32TruncSatF64U
        | Op::I64TruncSatF32S
        | Op::I64TruncSatF32U
        | Op::I64TruncSatF64S
        | Op::I64TruncSatF64U
        | Op::I64Add128
        | Op::I64Sub128
        | Op::I64MulWideS
        | Op::I64MulWideU => Imm::None,
        Op::MemoryInit => {
            let data = r.read_var_u32()?;
            Imm::MemInit { data, mem: r.read_var_u32()? }
        }
        Op::DataDrop => Imm::Data(r.read_var_u32()?),
        Op::MemoryCopy => {
            let dst = r.read_var_u32()?;
            Imm::MemCopy { dst, src: r.read_var_u32()? }
        }
        Op::MemoryFill => Imm::MemIndex(r.read_var_u32()?),
        Op::TableInit => {
            let elem = r.read_var_u32()?;
            Imm::TableInit { elem, table: r.read_var_u32()? }
        }
        Op::ElemDrop => Imm::Elem(r.read_var_u32()?),
        Op::TableCopy => {
            let dst = r.read_var_u32()?;
            Imm::TableCopy { dst, src: r.read_var_u32()? }
        }
        Op::TableGrow | Op::TableSize | Op::TableFill => Imm::Table(r.read_var_u32()?),
        // `fb_op` / `fc_op` name no other op; reaching here is a generator/decoder mismatch.
        _ => return Err(DecodeError::IllegalOpcode(0xfc)),
    })
}

/// Read a GC struct-op immediate: a struct type index followed by a field index.
fn read_gc_field(r: &mut Reader) -> DecodeResult<Imm> {
    let type_index = r.read_var_u32()?;
    let field = r.read_var_u32()?;
    Ok(Imm::GcField { type_index, field })
}

/// Read a `br_on_cast` / `br_on_cast_fail` immediate: a flags byte (bit 0 = src nullable,
/// bit 1 = dst nullable), a label index, then the src & dst heap types.
fn read_br_cast(r: &mut Reader) -> DecodeResult<Imm> {
    let flags = r.read_byte()?;
    // ⚠️ Only those two bits are defined (GC §5.4.6). The byte was read for its two bits and the
    // rest thrown away, so `br_on_cast 0xff` decoded as `br_on_cast 0x03` and RAN — wasm-tools
    // answers "invalid cast flags: 11111111". Verified against it across `0x00..=0xff`.
    if flags & !0b11 != 0 {
        return Err(DecodeError::InvalidCastFlags(flags)); // at the flags byte
    }
    let label = r.read_var_u32()?;
    let src_ht = read_heap_type(r)?;
    let dst_ht = read_heap_type(r)?;
    Ok(Imm::BrCast(Box::new(BrCast {
        label,
        src: RefType {
            nullable: flags & 0b01 != 0,
            heap: src_ht,
        },
        dst: RefType {
            nullable: flags & 0b10 != 0,
            heap: dst_ht,
        },
    })))
}

/// Read a load/store memarg. Multi-memory: bit 6 of the alignment flags an explicit
/// memory index that follows (before the offset); else memory 0. The offset is a full
/// `u64` (the 32-bit-memory ceiling is a validation rule, not a decode one).
fn read_mem_arg(r: &mut Reader) -> DecodeResult<MemArg> {
    let mut alignment = r.read_var_u32()?;
    // §5.4.7 + multi-memory: the flags field is an alignment **exponent** plus `0x40` for "a memory
    // index follows". Nothing above that bit is defined, so a larger value is MALFORMED — not a
    // large alignment for the validator to reject. `align.wast` asserts exactly that distinction
    // for the flags bytes `0x80 0x01` (2**128) and `0x80 0x02` (2**256), and reading them as
    // alignments gave the right verdict at the wrong stage.
    if alignment >= 0x80 {
        return Err(DecodeError::MalformedMemopFlags);
    }
    let mut memory = 0u32;
    let memory_flag = alignment & 0x40 != 0;
    if memory_flag {
        alignment &= !0x40u32;
        memory = r.read_var_u32()?;
    }
    let offset = r.read_var_u64()?;
    Ok(MemArg {
        alignment: alignment as u8, // below 0x40: refused past 0x7f above, and bit 6 taken out
        offset,
        memory,
        memory_flag,
    })
}

/// Decode a `0xFD` SIMD op given its sub-opcode. Decoding is complete for the whole
/// family; execution supports a subset (added at T5).
fn decode_simd(r: &mut Reader, sub: u32) -> DecodeResult<Instr> {
    let mut s = Simd {
        sub,
        mem: MemArg {
            alignment: 0,
            offset: 0,
            memory: 0,
            memory_flag: false,
        },
        lane: 0,
        bytes: 0,
    };
    match sub {
        0x00..=0x0b | 0x5c | 0x5d => s.mem = read_mem_arg(r)?, // v128.load* / store / load{32,64}_zero
        0x54..=0x5b => {
            // v128.load/store lane: memarg + a lane index.
            s.mem = read_mem_arg(r)?;
            s.lane = r.read_byte()?; // its range is the validator's (`simd_lane_count`)
        }
        0x0c | 0x0d => {
            // v128.const / i8x16.shuffle: 16 immediate bytes (little-endian).
            let mut v: u128 = 0;
            for i in 0..16u32 {
                // shuffle's bytes are lane indices selecting from two 16-byte operands, which the
                // validator holds below 32; v128.const bytes are literal data.
                let b = r.read_byte()?;
                v |= (b as u128) << (i * 8);
            }
            s.bytes = v;
        }
        0x15..=0x22 => {
            // extract_lane / replace_lane.
            s.lane = r.read_byte()?; // its range is the validator's (`simd_lane_count`)
        }
        _ => {
            // ⚠️ `sub <= MAX_SIMD_SUB` is NOT the same question as "this sub-opcode exists": the
            // 0xFD space is not dense. A ceiling alone accepted 20 unassigned sub-opcodes, each
            // decoding to an `Op::Simd` the interpreter would then be asked to run.
            if sub > MAX_SIMD_SUB || UNASSIGNED_SIMD.contains(&sub) {
                return Err(DecodeError::UnknownSubopcode { prefix: 0xfd, code: sub });
            }
        }
    }
    // `offset` is filled in by the caller at push time, which is the only place the instruction's
    // start is known — a decoder for one family cannot see it.
    Ok(Instr {
        op: Op::Simd,
        offset: 0,
        imm_delta: 0,
        imm_len: 0,
        imm: Imm::Simd(Box::new(s)),
    })
}

/// Decode a `0xFE` atomic op. `atomic.fence` (0x03) carries a reserved byte; every other
/// op carries a memarg. Sub-opcodes outside the defined set are rejected at decode.
fn decode_atomic(r: &mut Reader, sub: u32) -> DecodeResult<Instr> {
    let mut at = Atomic {
        sub,
        mem: MemArg {
            alignment: 0,
            offset: 0,
            memory: 0,
            memory_flag: false,
        },
    };
    match sub {
        0x03 => {
            // atomic.fence's operand is a RESERVED byte, not a memory index: it must be 0x00
            // (threads §5.4.9). Reading it and discarding it accepted `0xFE 0x03 0x01`, which
            // wasm-tools calls "nonzero byte after `atomic.fence`".
            if r.read_byte()? != 0x00 {
                return Err(DecodeError::MalformedFlag("nonzero byte after `atomic.fence`"));
            }
        }
        0x00 | 0x01 | 0x02 | 0x10..=MAX_ATOMIC_SUB => at.mem = read_mem_arg(r)?,
        _ => return Err(DecodeError::UnknownSubopcode { prefix: 0xfe, code: sub }),
    }
    Ok(Instr {
        op: Op::Atomic,
        offset: 0,
        imm_delta: 0,
        imm_len: 0,
        imm: Imm::Atomic(Box::new(at)),
    })
}

/// Read a `try_table` immediate: a block type followed by a vector of catch clauses.
fn read_try_table(r: &mut Reader) -> DecodeResult<Imm> {
    let block_type = read_block_type(r)?;
    let n = r.read_count_with(crate::module::bounded(crate::module::limits::CATCHES, "catches"))?;
    let mut catches = Vec::with_capacity(r.cap(n));
    for _ in 0..n {
        let kind = match r.read_byte()? {
            0x00 => CatchKind::Catch,
            0x01 => CatchKind::CatchRef,
            0x02 => CatchKind::CatchAll,
            0x03 => CatchKind::CatchAllRef,
            byte => return Err(DecodeError::InvalidLeadingByte { byte, what: "catch" }),
        };
        let tag = match kind {
            CatchKind::Catch | CatchKind::CatchRef => r.read_var_u32()?,
            CatchKind::CatchAll | CatchKind::CatchAllRef => 0,
        };
        let label = r.read_var_u32()?;
        catches.push(Catch { kind, tag, label });
    }
    Ok(Imm::TryTable(Box::new(TryTable {
        block_type,
        catches,
    })))
}

/// [`decode_body_at`] with each instruction handed to `hook` as soon as it is read; `false` stops the
/// read, returning the instructions so far (the merged decode + validate path, `module::decode_validated`).
pub(crate) fn decode_body_checked(body: &[u8], origin: usize, hook: &mut dyn FnMut(&Instr) -> bool) -> DecodeResult<Vec<Instr>> {
    let mut r = Reader::with_origin(body, origin);
    let mut cur = r.abs_pos();
    let mut stopped = false;
    let res = decode_expr_from(&mut r, &mut cur, false, Some(&mut |i: &Instr| {
        let go = hook(i);
        stopped = !go;
        go
    }));
    if let Err(e) = &res {
        note_expr_failure(&r, cur, e);
    }
    let mut list = res?;
    if stopped {
        return Ok(list);
    }
    if !r.at_end() {
        crate::reader::note_decode_at(r.abs_pos());
        return Err(DecodeError::UnbalancedEnd);
    }
    list.shrink_to_fit();
    Ok(list)
}

/// Decode a function body's raw bytes into a flat instruction list. Nesting and branch
/// targets are left to validation. Owned immediates are freed when the `Vec` drops.
///
/// The body is the *whole* expression, so nothing may follow its terminating `end`.
pub fn decode_body(body: &[u8]) -> DecodeResult<Vec<Instr>> {
    decode_body_at(body, 0)
}

/// [`decode_body`] for a body that begins `origin` bytes into the module, so a failure in it is
/// noted at its absolute offset (`module::last_decode_offset`, 3.0.0).
pub(crate) fn decode_body_at(body: &[u8], origin: usize) -> DecodeResult<Vec<Instr>> {
    let mut r = Reader::with_origin(body, origin);
    let mut list = decode_expr(&mut r)?;
    if !r.at_end() {
        crate::reader::note_decode_at(r.abs_pos());
        return Err(DecodeError::UnbalancedEnd);
    }
    // Trimmed: the growing vector kept up to twice its length, and a one-instruction body held four slots
    // (efficiency review, 2026-11-24).
    list.shrink_to_fit();
    Ok(list)
}

/// Decode one `expr` (§5.4.9) from `r`, stopping **after** the `end` that terminates it and
/// leaving the reader on the next byte. Nesting and branch targets are left to validation.
///
/// 🔒 **THIS IS THE ONE AUTHORITY ON THE INSTRUCTION GRAMMAR.** It exists because there used to be
/// a second one: `module.rs` carried a hand-written `skip_const_expr` whose only job was to find an
/// init expression's `end` without mistaking an operand byte for it, and which therefore had to
/// know every constant instruction's immediate shape. It knew a *subset*, which is the T10a
/// mechanism exactly — and it cost two defects, both found on 2026-09-19 and both the
/// **reject-valid** direction:
///   * `struct.new_desc` / `struct.new_default_desc` (custom-descriptors, `0xFB 0x20`/`0x21`) were
///     absent from its match, so their type index stayed in the stream as an opcode. With type
///     index 11 that byte is `0x0B` — `end` — and the expression "terminated" early, leaving the
///     global section short: `decode failed: section size mismatch` on a module wasm-tools accepts.
///   * `ref.null`'s heap type was read with a bare `read_var_s33`, which cannot see the
///     custom-descriptors `exact` prefix (`0x62 typeidx`), so `(ref.null (exact 11))` mis-skipped
///     the same way — a **fourth** private copy of the heap-type grammar.
///
/// Both vanish structurally here: a const expr is decoded by the decoder that decodes everything
/// else, so an instruction cannot be legal in a body and unknown in an initializer ever again.
pub fn decode_expr(r: &mut Reader) -> DecodeResult<Vec<Instr>> {
    // 🆕 3.0.0 (review I1 sibling C; P2, P3): a failure is noted where wasmtime reports it — at the
    // start of the value just read (a block type, a `br_table` count, an opcode), at the LEB byte that
    // overflowed, where the next byte was needed when the input ran out, and at the INSTRUCTION for
    // `atomic.fence`'s nonzero reserved byte (wasmtime: "nonzero byte after `atomic.fence`" at the 0xFE).
    decode_expr_mode(r, false)
}

/// Decode a CONSTANT expression (a global's, an element's or a data segment's): wasmtime ends one at its first
/// `end`, at any depth — an `end` that leaves a block open is "control frames remain at end of expression" — and
/// its bytes running out is the section's end ("unexpected end-of-file").
pub(crate) fn decode_const_expr(r: &mut Reader) -> DecodeResult<Vec<Instr>> {
    decode_expr_mode(r, true)
}

/// The first instruction of `bytes`, read as in a constant expression — for its name in a refusal's words
/// (W5) — or `None` if it does not decode. Notes no failure.
pub(crate) fn first_instr(bytes: &[u8]) -> Option<Instr> {
    let mut r = Reader::new(bytes);
    let mut cur = 0;
    decode_expr_from(&mut r, &mut cur, true, Some(&mut |_: &Instr| false)).ok()?.into_iter().next()
}

fn decode_expr_mode(r: &mut Reader, is_const: bool) -> DecodeResult<Vec<Instr>> {
    let mut cur = r.abs_pos();
    let res = decode_expr_from(r, &mut cur, is_const, None);
    if let Err(e) = &res {
        note_expr_failure(r, cur, e);
    }
    res
}

/// Note where wasmtime reports an expression's decode failure `e` (`cur`: the instruction being read).
fn note_expr_failure(r: &Reader, cur: usize, e: &DecodeError) {
    match e {
        // wasmtime reports these at the INSTRUCTION
        DecodeError::MalformedFlag(_) | DecodeError::UnknownSubopcode { .. } | DecodeError::SimdIndexOutOfBounds => {
            crate::reader::note_decode_at(cur);
        }
        // …this just after its opcode byte
        DecodeError::OutsideBlock { .. } => crate::reader::note_decode_at(cur + 1),
        DecodeError::MissingEnd | DecodeError::ExprFramesRemain => crate::reader::note_decode_at(r.abs_pos()),
        other => crate::reader::note_failure(r, other),
    }
}

fn decode_expr_from(
    r: &mut Reader,
    cur: &mut usize,
    is_const: bool,
    mut hook: Option<&mut dyn FnMut(&Instr) -> bool>,
) -> DecodeResult<Vec<Instr>> {
    let mut list: Vec<Instr> = Vec::new();
    // Each instruction, once read, is handed to `hook` (the merged path's validator): `false` stops the
    // read there, and the list so far is returned — the hook holds the reason.
    macro_rules! emit {
        ($i:expr) => {{
            list.push($i);
            if let Some(h) = hook.as_mut() {
                if !h(list.last().expect("just pushed")) {
                    return Ok(list);
                }
            }
        }};
    }
    // The structures open inside the expression, innermost last (see [`control`]); empty — and so never
    // allocated — for a flat expression such as almost every constant one.
    let mut frames: Vec<u8> = Vec::new();
    let mut open = true;

    while open {
        // The expression's terminator has not been read. A body's bytes ending here leave blocks open
        // ("control frames remain"); a constant expression's run on into its section, which has ended.
        if r.at_end() {
            return Err(if is_const { DecodeError::UnexpectedEof } else { DecodeError::MissingEnd });
        }
        // Where this instruction starts, for trap backtraces. Captured before the opcode byte is
        // consumed, so it points at the instruction rather than its first immediate.
        *cur = r.abs_pos();
        let at = u32::try_from(r.pos()).unwrap_or(u32::MAX);
        let b0 = r.read_byte()?;

        if b0 == 0xfb || b0 == 0xfc {
            // A prefixed op: a LEB sub-opcode names the internal `Op`. WHICH op is a D1 fact,
            // GENERATED (`tables::fb_op` / `tables::fc_op`, letter H10 step 2); HOW its immediates
            // read is wasmrt's own representation, matched on the op below. ⚠️ The sub-opcode is a
            // var_u32, which is what makes the testsuite's deliberately OVERLONG encodings decode
            // (`wide-arithmetic.wast` spells `fc 93 80 00` …). *(Until 2026-10-24 the sub-opcode →
            // op numbering was written here by hand, and again in the assembler.)*
            let sub = r.read_var_u32()?;
            let (op, nullable) = if b0 == 0xfb {
                crate::tables::fb_op(sub).ok_or(DecodeError::UnknownSubopcode { prefix: 0xfb, code: sub })?
            } else {
                (crate::tables::fc_op(sub).ok_or(DecodeError::UnknownSubopcode { prefix: 0xfc, code: sub })?, false)
            };
            let imm_at = r.pos();
            let imm = read_prefixed_immediate(&mut *r, op, nullable)?;
            let (imm_delta, imm_len) = imm_span(at, imm_at, r.pos());
            emit!(Instr { offset: at, op, imm_delta, imm_len, imm });
            continue;
        }

        if b0 == 0xfd {
            let sub = r.read_var_u32()?;
            let imm_at = r.pos();
            let i = decode_simd(&mut *r, sub)?;
            let (imm_delta, imm_len) = imm_span(at, imm_at, r.pos());
            emit!(Instr { offset: at, imm_delta, imm_len, ..i });
            continue;
        }

        if b0 == 0xfe {
            let sub = r.read_var_u32()?;
            let imm_at = r.pos();
            let i = decode_atomic(&mut *r, sub)?;
            let (imm_delta, imm_len) = imm_span(at, imm_at, r.pos());
            emit!(Instr { offset: at, imm_delta, imm_len, ..i });
            continue;
        }

        // A single-byte opcode, and its effect on the open structures — judged BEFORE its immediates, as
        // wasmtime judges `else` / `catch` / `delegate` (so `delegate`'s label is not read outside a `try`).
        let op = Op::from_u8(b0).ok_or(DecodeError::IllegalOpcode(b0))?;
        open = control(&mut frames, op, is_const)?;

        // ✅ **THE RAW-INTERNAL-TAG GUARD IS GONE, and it cannot come back.** It listed five
        // disjoint byte ranges by hand and had to be extended every time an internal tag was
        // added — the GC array ops needed it in 2026-08-19, the externref bridge in 2026-08-20,
        // wide arithmetic on 2026-09-17. Every internal tag now sits at `0x100+`, so
        // `Op::from_u8` — which takes a `u8` — *cannot* return one, and a raw synthetic-tag byte
        // is refused below by the plain "not a single-byte opcode" path. The invariant is
        // structural instead of maintained. `rejects_raw_internal_tag_bytes` still pins the
        // behaviour; only the mechanism changed.

        let imm_at = r.pos();
        let imm = match immediate_kind(b0) {
            ImmKind::None => Imm::None,
            ImmKind::BlockType => Imm::BlockType(read_block_type(&mut *r)?),
            ImmKind::Label => Imm::Label(r.read_var_u32()?),
            ImmKind::BrTable => {
                let n = r.read_count()?; // no separate limit: a target takes a byte, and the body's size bounds them
                let mut labels = Vec::with_capacity(r.cap(n));
                for _ in 0..n {
                    labels.push(r.read_var_u32()?);
                }
                Imm::BrTable(Box::new(BrTable { labels, default: r.read_var_u32()? }))
            }
            ImmKind::Func => Imm::Func(r.read_var_u32()?),
            ImmKind::CallIndirect => {
                let type_index = r.read_var_u32()?;
                let at = r.pos();
                let table_at = u32::try_from(r.pos()).unwrap_or(u32::MAX);
                let table = r.read_var_u32()?;
                Imm::CallIndirect(CallIndirect { type_index, table, overlong: r.pos() - at > 1, table_at })
            }
            ImmKind::Local => Imm::Local(r.read_var_u32()?),
            ImmKind::Global => Imm::Global(r.read_var_u32()?),
            ImmKind::Table => Imm::Table(r.read_var_u32()?),
            ImmKind::Mem => Imm::Mem(read_mem_arg(&mut *r)?),
            ImmKind::MemIndex => Imm::MemIndex(r.read_var_u32()?),
            ImmKind::I32c => Imm::I32(r.read_var_i32()?),
            ImmKind::I64c => Imm::I64(r.read_var_i64()?),
            ImmKind::F32c => Imm::F32(r.read_f32_bits()?),
            ImmKind::F64c => Imm::F64(r.read_f64_bits()?),
            ImmKind::SelectTypes => {
                let n = r.read_count()?; // more than one is invalid; the bytes bound the count
                let mut tys = Vec::with_capacity(r.cap(n));
                for _ in 0..n {
                    // A value type's first byte is one LEB byte in `0x40..=0x7f` — a negative
                    // s33 — so it reads exactly as a block type's does, minus the index and
                    // `0x40` cases a value type cannot be. No range check: any other byte maps
                    // to a value no arm of `read_value_type_from` accepts (a range guard here
                    // was written, mutation-tested, and could not fail — so it is not here).
                    // ⚠️ This read the byte as `ValType::from_bits` until 2026-09-19, which
                    // accepted wasmrt's INTERNAL tags as wire bytes and could not read the long
                    // form `0x63`/`0x64` at all, so `select (result (ref $t))` never decoded.
                    let b = r.read_byte()?;
                    tys.push(read_value_type_from(&mut *r, i64::from(b) - 0x80)?);
                }
                Imm::SelectTypes(tys.into_boxed_slice())
            }
            ImmKind::RefType => Imm::RefType(read_heap_type(&mut *r)?),
            ImmKind::Tag => Imm::Tag(r.read_var_u32()?),
            ImmKind::TryTable => read_try_table(&mut *r)?,
            // These kinds belong to `0xFB`/`0xFC`-prefixed ops decoded above; reaching
            // here means a raw synthetic-tag byte, which is malformed.
            ImmKind::Unsupported => return Err(DecodeError::IllegalOpcode(b0)),
        };

        let (imm_delta, imm_len) = imm_span(at, imm_at, r.pos());
        emit!(Instr { op, offset: at, imm_delta, imm_len, imm });
    }

    // An `expr` is terminated by its matching `end` (§5.4.9); the loop above exits only when that
    // `end` has been read, and reports the "ran out of bytes first" case as `MissingEnd`.
    //
    // ⚠️ This was a **terminator** check — "the last instruction is an `end`" — on the reasoning
    // that full balance is `precompute_control_flow`'s job and two authorities on one rule is
    // worse than none. The reasoning holds for *which* `end` closes *which* opener, which is what
    // that pass computes; it does not hold for whether they balance at all, and the difference is
    // a whole STAGE. `binary.wast`'s `br_table` fixture — one target declared, two given, so the
    // extra byte decodes as a `block` that is never closed — still ends in an `end`, passed here,
    // and was refused by the validator as `ControlUnderflow`: an `assert_malformed` answered with
    // an `assert_invalid` verdict. A counter is not a second authority on nesting; it is the
    // weaker property the decoder is entitled to check on its own.
    Ok(list)
}

// Kinds of open structure, for [`control`].
const F_BLOCK: u8 = 0; // block, loop, try_table
const F_IF: u8 = 1;
const F_ELSE: u8 = 2;
const F_TRY: u8 = 3; // legacy try
const F_CATCH: u8 = 4; // legacy catch
const F_CATCH_ALL: u8 = 5; // legacy catch_all

/// One instruction's effect on the open structures, by wasmtime's rules: `else` needs an `if`, `catch` and
/// `catch_all` a legacy `try` (or its `catch`), `delegate` a legacy `try` (which it closes). Returns whether
/// the expression is still open: an `end` with nothing open closes it — and in a constant expression the first
/// `end` does, at any depth.
fn control(frames: &mut Vec<u8>, op: Op, is_const: bool) -> DecodeResult<bool> {
    let outside = |found, frame| Err(DecodeError::OutsideBlock { found, frame });
    match op {
        Op::Block | Op::Loop | Op::TryTable => frames.push(F_BLOCK),
        Op::If => frames.push(F_IF),
        Op::TryLegacy => frames.push(F_TRY),
        Op::Else => match frames.last_mut() {
            Some(k) if *k == F_IF => *k = F_ELSE,
            _ => return outside("else", "If"),
        },
        Op::CatchLegacy | Op::CatchAll => match frames.last_mut() {
            Some(k) if *k == F_TRY || *k == F_CATCH => *k = if op == Op::CatchLegacy { F_CATCH } else { F_CATCH_ALL },
            _ => return outside(if op == Op::CatchLegacy { "catch" } else { "catch_all" }, "LegacyTry"),
        },
        Op::Delegate => match frames.last() {
            Some(&F_TRY) => {
                frames.pop();
            }
            _ => return outside("delegate", "LegacyTry"),
        },
        Op::End if is_const => {
            return if frames.is_empty() { Ok(false) } else { Err(DecodeError::ExprFramesRemain) };
        }
        Op::End => return Ok(frames.pop().is_some()),
        _ => {}
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn simple_body_local_add_end() {
        // local.get 0 ; local.get 1 ; i32.add ; end
        let body = [0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b];
        let instrs = decode_body(&body).unwrap();
        assert_eq!(instrs.len(), 4);
        assert_eq!(instrs[0], Instr { offset: 0, imm_delta: 1, imm_len: 1, op: Op::LocalGet, imm: Imm::Local(0) });
        assert_eq!(instrs[1], Instr { offset: 2, imm_delta: 1, imm_len: 1, op: Op::LocalGet, imm: Imm::Local(1) });
        assert_eq!(instrs[2], Instr { offset: 4, imm_delta: 1, imm_len: 0, op: Op::I32Add, imm: Imm::None });
        assert_eq!(instrs[3].op, Op::End);
    }

    #[test]
    fn immediates_block_const_load() {
        // block (result i32) ; i32.const -3 ; i32.load align=2 offset=8 ; end ; end
        // ⚠️ TWO `end`s: the block's and the body's. The fixture had one and decoded anyway until
        // the decoder started counting — an unbalanced body the test itself was asserting on.
        let body = [0x02, 0x7f, 0x41, 0x7d, 0x28, 0x02, 0x08, 0x0b, 0x0b];
        let instrs = decode_body(&body).unwrap();
        assert_eq!(instrs.len(), 5);
        assert_eq!(instrs[0].imm, Imm::BlockType(BlockType::Value(ValType::I32)));
        assert_eq!(instrs[1].imm, Imm::I32(-3));
        assert_eq!(
            instrs[2].imm,
            Imm::Mem(MemArg { alignment: 2, offset: 8, memory: 0, memory_flag: false })
        );
        assert_eq!(instrs[3].op, Op::End);
    }

    #[test]
    fn decodes_br_table() {
        // br_table 0 1 (default 2)
        let body = [0x0e, 0x02, 0x00, 0x01, 0x02, 0x0b];
        let instrs = decode_body(&body).unwrap();
        assert_eq!(instrs.len(), 2); // br_table + the terminating `end`
        assert_eq!(
            instrs[0].imm,
            Imm::BrTable(Box::new(BrTable { labels: vec![0, 1], default: 2 }))
        );
    }

    #[test]
    fn rejects_block_type_index_out_of_s33_range() {
        // block with an s33 whose bit 32 is set but higher bits don't sign-extend it —
        // 2^32 is out of s33 range, so readVarS33 rejects it as malformed.
        let body = [0x02, 0x80, 0x80, 0x80, 0x80, 0x10];
        assert_eq!(decode_body(&body), Err(DecodeError::LebOverflow { ty: "var_s33", too_long: true }));
        // An over-long (>5-byte) s33 encoding of a small index is also rejected.
        let overlong = [0x02, 0x80, 0x80, 0x80, 0x80, 0x80, 0x00];
        assert_eq!(decode_body(&overlong), Err(DecodeError::LebOverflow { ty: "var_s33", too_long: true }));
    }

    #[test]
    fn select_t_rejects_invalid_valtype() {
        // select_t (0x1c), 1 result type, 0x50 — not a value type → rejected, as "invalid value type"
        // (wasm-tools 1.263; it said UnsupportedOpcode until 2026-11-23, review P3).
        assert_eq!(
            decode_body(&[0x1c, 0x01, 0x50]),
            Err(DecodeError::BadValType)
        );
        // A valid typed select (i32 = 0x7f) still decodes.
        let ok = decode_body(&[0x1c, 0x01, 0x7f, 0x0b]).unwrap();
        assert_eq!(ok[0].op, Op::SelectT);
        assert_eq!(ok[0].imm, Imm::SelectTypes(vec![BlockType::Value(ValType::I32)].into_boxed_slice()));
    }

    #[test]
    fn decodes_simd_v128_const() {
        // 0xfd 0x0c <16 bytes> — v128.const with a 1,2,3,4 (i32x4) little-endian payload.
        let body = [0xfd, 0x0c, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0, 0x0b];
        let instrs = decode_body(&body).unwrap();
        assert_eq!(instrs[0].op, Op::Simd);
        let Imm::Simd(s) = &instrs[0].imm else {
            panic!("expected a SIMD immediate");
        };
        assert_eq!(s.sub, 0x0c);
        assert_eq!(s.bytes, 1 | (2u128 << 32) | (3u128 << 64) | (4u128 << 96));
    }

    #[test]
    fn decodes_fc_memory_copy() {
        // 0xfc 0x0a 0x00 0x00 — memory.copy dst-mem 0, src-mem 0.
        let instrs = decode_body(&[0xfc, 0x0a, 0x00, 0x00, 0x0b]).unwrap();
        assert_eq!(
            instrs[0],
            Instr { offset: 0, imm_delta: 2, imm_len: 2, op: Op::MemoryCopy, imm: Imm::MemCopy { dst: 0, src: 0 } }
        );
    }

    /// **The assumption the backtrace design rests on: `Instr::offset` is free.** `Imm` is 64 bytes at
    /// 16-byte alignment, so `Instr` was already 80 with 15 bytes of padding after the one-byte
    /// opcode, and the `u32` lands in that padding.
    ///
    /// Pinned because it stops being true the moment `Imm` shrinks — at which point the offset starts
    /// costing 16 bytes per instruction and the trade should be **re-decided**, not silently paid.
    /// An optimization pass that shrinks `Imm` (a live T11 candidate) will fail here and be told why.
    ///
    /// 🔁 **3.0.0 (2026-11-23): `Instr` is 64 bytes, down from 80.** `MemArg::memory_flag` (a `bool`)
    /// gave `Imm` a niche for its discriminant, so `Imm` shrank from 64 to 48 — and the three `u32`s
    /// (`offset`, `imm_at`, `imm_len`) plus the `u16` opcode fill the 16 bytes after it exactly.
    /// Re-decided rather than silently paid: every field is still free, and each instruction is 16
    /// bytes smaller.
    ///
    /// 🔁 **4.0.0 (W5, item 7): `Instr` is 32 bytes, down from 64.** `Imm` is 24 (its large, rare
    /// payloads boxed; [`Imm`]'s note). Re-decided: at 40 bytes — the three `u32`s and the opcode in
    /// the 16 after `Imm` — the steady loop measured 4–8% SLOWER than at 64. The immediates' start
    /// became a one-byte delta (`imm_delta`, at most 6) and their length a saturating byte (only "is
    /// it 1" is asked), so `offset`, the opcode and both bytes fill the 8 after `Imm` exactly: a power
    /// of two again, and half the old size.
    #[test]
    fn the_instruction_offset_costs_nothing() {
        assert_eq!(core::mem::size_of::<Imm>(), 24, "Imm changed size; see the doc above");
        assert_eq!(
            core::mem::size_of::<Instr>(),
            32,
            "Instr changed size — `offset`, `imm_delta` and `imm_len` may no longer be free; see above"
        );
    }

    /// The offset points at the instruction's own first byte, not at its immediates, and not at the
    /// following instruction — which is what a backtrace consumer expects to map to source.
    #[test]
    fn offsets_point_at_the_start_of_each_instruction() {
        // i32.const 1 (2 bytes) ; i32.const 300 (3 bytes: 0x41 + 2-byte LEB) ; drop ; end
        let body = [0x41, 0x01, 0x41, 0xac, 0x02, 0x1a, 0x0b];
        let instrs = decode_body(&body).unwrap();
        assert_eq!(
            instrs.iter().map(|i| i.offset).collect::<Vec<_>>(),
            vec![0, 2, 5, 6]
        );
    }

    #[test]
    fn rejects_unknown_opcode() {
        assert_eq!(decode_body(&[0xff]), Err(DecodeError::IllegalOpcode(0xff)));
    }

    /// An expression's control structures must BALANCE, and its last `end` is the expression's own
    /// (§5.4.9). Without this, a body that ran out of bytes — or one with an opener nobody closed —
    /// decoded fine and was only refused later by the validator's control stack, as
    /// `ControlUnderflow`: an `assert_malformed` answered with an `assert_invalid` verdict.
    #[test]
    fn rejects_an_expression_with_no_terminating_end() {
        // i32.const 1 ; drop — and then nothing.
        assert_eq!(
            decode_body(&[0x41, 0x01, 0x1a]),
            Err(DecodeError::MissingEnd)
        );
        // An empty expression has no `end` either.
        assert_eq!(decode_body(&[]), Err(DecodeError::MissingEnd));
        // The same bytes terminated properly decode.
        assert!(decode_body(&[0x41, 0x01, 0x1a, 0x0b]).is_ok());
        assert!(decode_body(&[0x02, 0x40, 0x0b, 0x0b]).is_ok()); // block … end, then the body's end

        // **The boundary this test used to concede.** `block … end` with the function's own `end`
        // missing still *ends* in an `end`, so a terminator check passed it and the imbalance was
        // left to `precompute_control_flow` at instantiation and to the validator. The decoder
        // counts now, so it is refused here — where a malformed encoding belongs.
        assert_eq!(decode_body(&[0x02, 0x40, 0x0b]), Err(DecodeError::MissingEnd));
        // …and the mirror: an `end` past the expression's own terminator.
        assert_eq!(
            decode_body(&[0x41, 0x01, 0x1a, 0x0b, 0x0b]),
            Err(DecodeError::UnbalancedEnd)
        );
        // `delegate` terminates a legacy `try` in place of an `end`, so it closes one too.
        assert!(decode_body(&[0x06, 0x40, 0x18, 0x00, 0x0b]).is_ok());
    }

    #[test]
    fn rejects_raw_internal_tag_bytes() {
        // Every byte that once WAS an internal tag, plus the prefix bytes. Their real wire form
        // is a prefix + sub-opcode, so as a bare byte each is simply not an opcode.
        //
        // 🔒 **The property outlived its mechanism.** These used to be refused by a hand-listed
        // guard over five byte ranges; they are refused now because the tags moved to `0x100+`
        // and `Op::from_u8` cannot produce one. The test does not care which — it pins the
        // ANSWER, which is why it survived the change that deleted the guard.
        for b in [
            0xe3u8, 0xe4, 0xe5, 0xed, 0xf0, 0xf1, 0xf2, 0xd7, 0xdb, 0xfa, 0x16, 0x17, 0x1d, 0x1e,
            0x27, 0xcd, 0xce, 0xcf, 0xff,
            // 🔴 `0xc5`–`0xcc` — the saturating truncations. These were ACCEPTED as raw bytes
            // until 2026-09-17 ("mirroring the wazmrt oracle", a rationale that retired on
            // 2026-08-11). wasmtime: *"illegal opcode: 0xc5"*. They are unassigned in the
            // single-byte space; the real encoding is `0xFC 0x00`–`0x07`.
            0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xcb, 0xcc,
        ] {
            assert_eq!(
                decode_body(&[b]),
                Err(DecodeError::IllegalOpcode(b)),
                "raw byte {b:#04x} must not be an opcode"
            );
        }
        // …and the real form of one of them still decodes.
        assert!(decode_body(&[0xfc, 0x00, 0x0b]).is_ok()); // i32.trunc_sat_f32_s
        // The real single-byte ops just below the range must still decode.
        assert!(decode_body(&[0xd1, 0x0b]).is_ok()); // ref.is_null
        assert!(decode_body(&[0xd4, 0x0b]).is_ok()); // ref.as_non_null
        assert!(decode_body(&[0xd6, 0x00, 0x0b]).is_ok()); // br_on_non_null <label>
    }

    #[test]
    fn from_u8_maps_wire_ops_only() {
        assert_eq!(Op::from_u8(0x6a), Some(Op::I32Add));
        assert_eq!(Op::from_u8(0x00), Some(Op::Unreachable));
        assert_eq!(Op::from_u8(0xd6), Some(Op::BrOnNonNull));
        // Prefix bytes and internal tags are not single-byte ops.
        assert_eq!(Op::from_u8(0xfb), None);
        assert_eq!(Op::from_u8(0xdb), None); // the SIMD internal tag
        assert_eq!(Op::from_u8(0xe3), None); // table.grow internal tag
        assert_eq!(Op::from_u8(0x16), None); // any.convert_extern internal tag
        assert_eq!(Op::from_u8(0x17), None); // extern.convert_any internal tag
        assert_eq!(Op::from_u8(0xc5), None); // i32.trunc_sat_f32_s — NOT a single-byte opcode
        assert_eq!(Op::from_u8(0xcc), None); // i64.trunc_sat_f64_u — likewise
        // 🔒 The structural version of the same claim: `from_u8` takes a `u8`, and every internal
        // tag is `>= 0x100`, so no byte can map to one. Checked over the whole space rather than
        // by example, because an example only covers the tag someone remembered.
        for b in 0u8..=0xff {
            if let Some(op) = Op::from_u8(b) {
                assert!(
                    (op as u16) <= 0xff,
                    "{} is an internal tag and must not be reachable from a wire byte",
                    op.text_name()
                );
                assert_eq!(op as u16, u16::from(b), "from_u8 must map a byte to its own tag");
            }
        }
    }

    #[test]
    fn text_names_round_trip() {
        // Every op with a text name must resolve back to itself — the property that keeps
        // the assembler's reverse map from drifting off the decoder's table.
        for b in 0u16..=0xff {
            if let Some(op) = Op::from_u8(b as u8) {
                let n = op.text_name();
                assert!(!n.is_empty(), "{op:?} has no text name");
                assert_eq!(Op::from_text_name(n), Some(op), "round-trip failed for {n}");
            }
        }
        // Spot-check the internal (prefixed-family) tags too.
        for op in [
            Op::MemoryInit,
            Op::DataDrop,
            Op::MemoryCopy,
            Op::MemoryFill,
            Op::TableInit,
            Op::ElemDrop,
            Op::TableCopy,
            Op::TableGrow,
            Op::TableSize,
            Op::TableFill,
            Op::ArrayNew,
            Op::ArrayNewDefault,
            Op::ArrayNewFixed,
            Op::ArrayGet,
            Op::ArrayGetS,
            Op::ArrayGetU,
            Op::ArraySet,
            Op::ArrayLen,
            Op::RefTest,
            Op::RefCastOp,
            Op::RefI31,
            Op::I31GetS,
            Op::I31GetU,
            Op::StructNew,
            Op::StructNewDefault,
            Op::StructGet,
            Op::StructGetS,
            Op::StructGetU,
            Op::StructSet,
            Op::BrOnCast,
            Op::BrOnCastFail,
            Op::AnyConvertExtern,
            Op::ExternConvertAny,
            Op::StructNewDesc,
            Op::StructNewDefaultDesc,
            Op::RefGetDesc,
            Op::RefCastDescEq,
            Op::BrOnCastDescEq,
            Op::BrOnCastDescEqFail,
        ] {
            assert_eq!(Op::from_text_name(op.text_name()), Some(op));
        }
    }

    #[test]
    fn family_tags_have_no_text_name() {
        // `0xFD`/`0xFE` members are named by their sub-opcode tables, not by the tag.
        assert_eq!(Op::Simd.text_name(), "");
        assert_eq!(Op::Atomic.text_name(), "");
        assert_eq!(Op::from_text_name(""), None);
    }

    #[test]
    fn spot_check_text_names() {
        assert_eq!(Op::from_text_name("i32.add"), Some(Op::I32Add));
        assert_eq!(Op::from_text_name("local.get"), Some(Op::LocalGet));
        assert_eq!(Op::from_text_name("i64.trunc_sat_f64_u"), Some(Op::I64TruncSatF64U));
        assert_eq!(Op::from_text_name("memory.copy"), Some(Op::MemoryCopy));
        assert_eq!(Op::from_text_name("try_table"), Some(Op::TryTable));
        assert_eq!(Op::from_text_name("throw_ref"), Some(Op::ThrowRef));
        assert_eq!(Op::from_text_name("struct.get_u"), Some(Op::StructGetU));
        assert_eq!(Op::from_text_name("ref.cast"), Some(Op::RefCastOp));
        // `select` resolves to the untyped form; the typed one carries a sentinel name
        // that source text cannot spell, so it never shadows it.
        assert_eq!(Op::from_text_name("select"), Some(Op::Select));
        assert_eq!(Op::from_text_name("nope.nope"), None);
    }
}
