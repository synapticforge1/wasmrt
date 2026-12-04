# W15 design: store GC objects at the width they are charged

Approved 2026-12-04 (owner: "approved", § 11) and BUILT the same day for 5.0.2: `HeapObject::data`, the codec
(`encode_ref` / `decode_ref`, `Pools::wide_hosts`), five tests (§ 7); S2 64,603 / 0 / 0. The descriptor question is
letter C63 to wazmrt. Line numbers below are from before the build: crates/wasmrt-core/src/interp.rs unless stated.

## 1. The problem, with numbers

Charge (contract with wazmrt, H47; unchanged here): `GC_HEADER_BYTES` 8 (l.120) + `gc_storage_bytes` per field
(l.4577: i8 1, i16 2, i32/f32 4, i64/f64 8, v128 16, any ref 8); `gc_object_bytes` l.4591, `gc_admit` l.4603.
Stored: `HeapObject { owner: u32, type_index: u32, fields: Vec<Value> }` (l.403) = 32 bytes in `gc_heap` (l.618),
plus one heap block of 16 bytes per field (`Value = u128`). Estimates below add ~16 bytes of allocator overhead
per block (a guess for Windows/glibc: round to 16, 8 to 16 of header).

| object | charged | stored now | ratio | stored after (A) | ratio |
|---|---|---|---|---|---|
| i8 array, 1000 | 1,008 | ~16,050 | 15.9x | ~1,040 | 1.03x |
| i32 array, 1000 | 4,008 | ~16,050 | 4.0x | ~4,040 | 1.01x |
| i64 or ref array, 1000 | 8,008 | ~16,050 | 2.0x | ~8,040 | 1.01x |
| struct (i32,i64,f32) | 24 | ~96 | 4x | ~56 | 2.3x |
| struct (i32) | 12 | ~64 | 5x | ~56 | 4.7x |

A = per-object `Box<[u8]>` (section 3). Default ceiling 256 MiB of charge today can cost 4 GiB of host (all-i8
arrays); after, payload is within ~1.0x of the charge, so the host cost is 256 MiB plus per-object overhead. The
object-count ceiling (`max_gc_objects`, 2^24) then dominates for tiny objects: 2^24 x ~56 = ~0.9 GiB.

## 2. Can every reference fit 64 bits? Yes, losslessly, if the field's static type is used. Not flat.

Facts (l.132-245, capi lib.rs:195-231): `Value` is u128. NULL = u64::MAX (high half 0). i31 = bit 63 + 31-bit
payload (l.3986, 7035). funcref = bit 63 clear, owner in 62..32 (31 bits), function index 31..0 (l.237-245).
GC ref = heap index (bits 63,62 clear in practice: bounded by `max_gc_objects`). exnref = index into `exn_store`
(l.2949-2954, < `max_exn_boxes`), null as above. HOST_TAG = bit 64, EXTERN_TAG = bit 65. A host address `n` is a
full u64 from the C ABI (wasmrt.h:130 `uint64_t ref`; only u64::MAX is null, lib.rs:223).

Why flat 64 bits fails: an anyref can hold null, 2^31 i31s, GC indices and host(n) for every u64 n (via
`any.convert_extern` of a host externref). That is more than 2^64 states. So a field cannot hold an arbitrary
host address plus its flag inline, and the answer is not "just drop the high bits".

What saves it: three facts.
1. **EXTERN_TAG is implied by the field's type.** Every non-null value in an extern-hierarchy slot is wrapped
   (guest `extern.convert_any`, capi `externalize(host_ref)`, wast.rs:1397); none in an any/func/exn slot is.
   So do not store it: encode `internalize(v)`, decode with `externalize` for an extern field.
2. **The hierarchy is invariant under subtyping** (a subtype cannot move a field between func/any/extern/exn;
   mutable fields are invariant, immutable covariant within a hierarchy). So the per-field encoding chosen from
   the accessing module's type is also right for an object another module allocated.
3. Only host addresses are wide. All else is verbatim.

Proposed encoding of a reference field, 8 bytes little-endian, `w`:

| hierarchy of the field | form | `w` |
|---|---|---|
| func, exn | null | `u64::MAX`; everything else verbatim (low 64 bits; bit 63 is clear for a funcref) |
| any, extern (after internalize) | null | `u64::MAX` |
| | i31 | verbatim: `1<<63 \| payload31` |
| | GC index | verbatim: index, bits 63..62 = 00 (guard: refuse to allocate at index >= 2^62) |
| | host address `n < 2^62` | `1<<62 \| n` (all real handles and pointers) |
| | host address `n >= 2^62` | `3<<62 \| k`, k = index into a new `Pools::wide_hosts: Vec<u64>` (interned; low 32 bits; bits 61..32 zero so it is never all-ones = null) |

Lossless on both sides, one `match w >> 62` on decode. The wide-host side table exists only for handles with the
top two bits set (never in practice; wast `host_ref` literals could reach it; test it). It grows only with
distinct such values the embedder supplies, so no guest-driven growth. Alternative (not recommended): narrow GC-stored
externref handles to 62 bits and trap otherwise. Charging 16 per reference would be a contract change with wazmrt
and halve the gain for reference arrays: not needed.

Non-reference fields store the low N bytes (`i32_value` etc. are zero-extended, l.44-74, so round trips are
bit-identical); v128 stores 16 bytes.

## 3. Storage layout
Phase 1 (recommended), per-object byte buffer:
`struct HeapObject { owner: u32, type_index: u32, data: Box<[u8]> }` = 24 bytes (was 32; update the assert l.418).
- Struct: packed, no padding, little-endian, field k at `offset[k] = sum(width[0..k])`; body = sum of widths =
  the charge exactly. Offsets are a prefix of a subtype's layout, so a cross-module `struct.get` is right.
  Precompute per type a `Layout { fields: [(offset u32, kind u8)], total }` (lazily per instance, O(types)).
- Array: `len * width`; width is a power of two (1,2,4,8,16), so `array.len` = `data.len() >> shift`. Empty array
  does not allocate.
- Unaligned LE access through safe `from_le_bytes(data[o..o+w].try_into())` (crate is `forbid(unsafe_code)`);
  the bounds check stays (today's `.get(field).ok_or(GcOutOfBounds)`), so a type confusion still traps rather than
  reading out of bounds.
- Descriptor (custom descriptors, `object_descriptor` l.4921): a trailing 8-byte any-encoded ref after the body.
  It is NOT charged today and would stay uncharged (8 bytes for descriptor-bearing types only). See open question 3.

Overhead after phase 1: 24 bytes in `gc_heap` + one allocator block per non-empty object (~16 estimate)
= ~40 bytes per object against the charged 8. So the charge cannot be exact per object; it is exact for the
payload. Docs should say: "fields at exactly their declared width, plus a fixed host overhead per object (about
40 bytes in this build, not counted)". Phase 2 (optional, only if measured worthwhile): one bump arena `Vec<u8>`
(never freed, which suits "no collector") with `HeapObject { owner: u32, type_index: u32, off: u64 }` = 16 bytes and
no allocator block: tiny struct ~28 bytes instead of ~56. Costs: transient 1.5x at growth, array length needs 4 more bytes.

## 4. Access-site inventory (all in interp.rs; nothing outside it touches GC storage)

- Allocation: `alloc_object` l.4977 (def) with 13 callers: runtime l.4026, 4036, 4064, 4122, 4132, 4146, 4773;
  constant expressions l.6954, 6978, 6986, 6995, 7003, 7017. Plus `gc_admit`/`gc_object_bytes` l.4591/4603.
- Direct `.fields` reads/writes: 14 sites. struct.get l.4086; struct.set l.4106; array.get l.4157; array.set l.4172;
  array.len l.4181; array.fill l.4198, 4205; array.copy l.4221, 4231, 4238; array.init_data/elem l.4793, 4824;
  descriptor l.4925. Heap-only readers needing no change (owner/type_index/len): l.4911, 4922, 5100.
- Helpers to replace: `pack_field` l.4876 (16 uses), `unpack_field` l.4886 (3), `default_field` l.4897 (5),
  `read_data_elem` l.4707 (2), `data_elem_width` l.4695, `ElemItems::range` l.296 (2), `HeapObject` l.403 + assert l.418.
- array.new_data / init_data (`exec_array_new_seg` l.4735, `exec_array_init_seg` l.4779): become a straight slice
  copy, since a data segment is already packed little-endian in the same widths.
- Outside the interpreter: none. capi has no heap access (only the limit setter lib.rs:650, header
  wasmrt.h:196-209, test tests.rs:962); wast.rs/wat.rs/module.rs/validate.rs touch only type-level
  `struct_fields`/`array_field`. Roughly 45 edited lines in one file, three new helpers (`encode_ref`,
  `decode_ref`, layout), one new `Pools` field.
- Tests touching it: ceiling tests l.9246, 9266, 9280, 9337, 9349 and `cli_run_modes.rs:143` (charge unchanged:
  must pass untouched); GC spec files in tests/ (gc_cross_module_type_index, externref_is_not_a_gc_index,
  funcref_cross_module_type_index) and the S2 suite.

## 5. Cost / benefit
Memory: section 1; i8 arrays -16x, i32 -4x, i64/ref -2x, small structs -40%, 8 bytes less per object header.
Speed (micro-measurement, scratch rustc -O, 1M random indexed reads x 200, 64K-element array; indicative only,
another agent is benchmarking): u128 i8-get 98-108 ms vs u8 i8-get 100-103 ms; u32 LE 88 ms; u64 LE 87-92 ms; u128
i64-get 92-95 ms. Equal within noise: the load itself is not the cost. Expect struct.get/array.get within +-2% in
the interpreter (dispatch dominates); small wins from cache footprint on large arrays (1/16 for i8); a few extra ops
for ref fields (`w >> 62` decode) and for narrowing on store. Clear wins: array.fill / array.copy / array.new_data
become memset/memmove-class (today a per-element 16-byte loop plus a temporary `Vec` in copy), and
array.new/new_default of large arrays write 1/16 of the bytes. struct.get gets a precomputed (offset, kind) in
place of today's `struct_fields` lookup + `get` + storage `match`. Confirm with the existing GC bench rows before/after.

## 6. Risks
1. A reference decoded wrong breaks type safety (a cast reading another type's fields). Mitigation: encode/decode
   are one function pair, exhaustively unit-tested per hierarchy over the representative values (null, i31 0/max,
   index 0/max, host 0, 2^62-1, 2^62, u64::MAX-1, funcref owner 0 and 2^31-1, extern-wrapped forms).
2. The "extern slot values are always wrapped" invariant (fact 1). It holds today; add a `debug_assert` in encode
   and a wast test; if an embedder path ever put an unwrapped value in an extern slot, decode would add the tag.
3. Offset prefix across modules: held by subtyping; pinned by gc_cross_module_type_index.wast.
4. Same-object `array.copy`: use `copy_within`; two objects need a split borrow or temp.
5. Heap index >= 2^62 would alias host forms: refuse in `gc_admit`. Keep layouts in a flat `Vec` by type index.

## 7. Tests and gates
- Spec suite S2: `bun scripts/behaviour-s2.ts` must stay 64,603/0/0 (the GC and extern/ref_test files are the
  guard for the encoding).
- New: (a) encode/decode round-trip table test (risk 1); (b) memory-measurement test: allocate an i8 array of
  n = 1M, i32, i64, ref arrays and a 3-field struct and assert `sum(data.len())` equals `gc_object_bytes - 8`
  exactly per object (expose a `#[cfg(test)]` accessor on `Pools`); (c) a wide-host test (externref 2^62 and
  u64::MAX-1 stored in a struct field and an array, read back equal, through the C ABI in capi tests.rs); (d) each
  opcode on each width: struct.get_s/_u on i8/i16 with values 0x80, 0x8000, 0xFF; array.fill/copy overlap on the
  same array and packed-to-packed; new_data/init_data bounds; (e) cross-module struct read of an object allocated
  in another instance with a subtype.
- Also `bun scripts/surface.ts --check` and the usual release gates.

## 8. Release level and docs
Public API: no change expected. `HeapObject`, layouts, `wide_hosts` are private; `GC_HEADER_BYTES`,
`gc_storage_bytes`, `ResourceLimits::max_gc_bytes` keep their signatures, so `surface.ts --check` should show no
diff (verify; docs are not in the surface). The charge is unchanged, so no trap boundary moves and the contract
with wazmrt (H47, v43: 8 + declared widths, default 1<<28) is untouched. Level: patch (5.0.2): behaviour-compatible,
less memory. Docs to finalize in that release (all currently say "notional, 16 per slot"):
- interp.rs l.340-364 `ResourceLimits::max_gc_bytes` and l.118-125 `GC_HEADER_BYTES` / `DEFAULT_MAX_GC_BYTES` comment
  (replace "16 times" and "4 GiB" with: payload stored at declared width; fixed per-object overhead; worst case
  256 MiB plus object-count x overhead);
- crates/wasmrt-capi/include/wasmrt.h l.196-209;
- README.md l.42-47 (and the status row in l.157 if it repeats it);
- crates/wasmrt/src/main.rs `--help` l.1950-1952 ("an i8 element is stored in 16");
- CHANGELOG.md, cmem/security-model.md l.137, cmem/interop-security.md and interop-cli-flags.md (tell wazmrt:
  "wasmrt now stores what it charges; no contract change"), cmem/open-work.md (close W15), release.md.

## 9. Recommendation
Approve phase 1: per-object `Box<[u8]>`, packed little-endian layout, 64-bit reference encoding of section 2 with
the type-implied extern flag and the wide-host table. It keeps the contract and the public surface, makes payload
exact, and is a mechanical change in one file with strong existing guards. Defer the arena (phase 2) until a
measurement shows the ~40-byte per-object overhead matters. Ship as 5.0.2 with the docs above.

## 10. Open questions for the owner
1. Wide host handles (>= 2^62): accept the small side table (recommended, lossless) or narrow the C ABI/docs to
   62-bit handles for GC-stored externrefs?
2. Per-object overhead: document "about 40 bytes, not counted" (recommended) or also charge it (a contract change
   with wazmrt, a bigger charge for every object; not recommended)?
3. Descriptor slot (custom descriptors): leave uncharged and document, or charge 8 more for such types? wazmrt's
   behaviour for it is unknown to me.
4. Patch release (5.0.2) or fold into the next minor? Phase 2 arena: only if a measurement demands it?

## 10. What wasmtime does (owner, 2026-12-04: "verify what wasmtime does for the W15 items")

Read in wasmtime's source (`main`, 2026-12-04: `crates/environ/src/gc.rs`, `gc/drc.rs`, `gc/null.rs`,
`runtime/vm/gc/gc_ref.rs`, `host_data.rs`, `func_ref.rs`, `config.rs`) and measured on wasmtime 51.0.0 (4 MiB GC
heap: `-O gc-heap-reservation=4194304,gc-heap-reservation-for-growth=0`):

- **Fields at their declared width**, each aligned to its own size, a struct padded to its largest alignment
  (at least 8); an array's elements packed after a 4-byte length. Measured: the largest array in 4 MiB is i8
  2,097,116, i64 262,139, anyref 524,279 — 1, 8 and 4 bytes an element, 36-40 bytes of header and padding.
- **A reference is 4 bytes** (`VMGcRef`, a u32): null 0, i31 `(v << 1) | 1`, a GC object an even heap index, a
  funcref an id into a side `FuncRefTable` (+1), an externref a small heap object whose payload is an id into a
  side host-data slab (+1). **Host values live in side tables, not in the field.**
- **The header is in the heap and counted:** 8 bytes (`VMGcHeader`: kind, type index) with the null collector, 24
  with the default DRC collector (plus a reference count and links); an array adds its 4-byte length.
- **The ceiling is real bytes:** the GC heap is a reservation (4 GiB default on 64-bit; `gc_heap_*` options,
  `ResourceLimiter`), headers and padding included; past it, the trap "GC heap out of memory". wasmtime collects
  (DRC); wasmrt does not, by the owner's decision on H47. The side tables are outside the heap and unbounded.
- **Custom descriptors:** not in wasmtime 51 (no `-W` flag) nor in the files read: nothing to compare.

## 11. Recommendations for 5.0.2 (each answers one of § 9's questions)

1. **Wide host values: a side table** (§ 4), as wasmtime keeps every host value in one. Do not narrow externref
   handles: the C ABI's `uint64_t` stays whole. The table is outside the charge, as wasmtime's is.
2. **Per-object overhead: document it, do not charge it.** The contract (8 + declared widths, H47) is what wazmrt
   charges too; wasmtime charges its real header, but a change would be a contract row for both runtimes and buys
   no safety the object-count ceiling (2^24) does not already give. Docs: "fields stored at their declared width;
   plus a fixed host overhead of about 24-40 bytes an object, outside the charge".
3. **The descriptor slot: leave it uncharged** for 5.0.2 (wasmtime has no reference behaviour), and ask wazmrt in
   a letter what it charges for it, so the two agree before either changes.
4. **Patch 5.0.2, no arena phase.** No public API changes (§ 7); the arena is a separate efficiency item, only if
   a measurement asks for it.
5. **Keep 8 bytes a reference.** wasmtime's 4 needs a 32-bit heap index and side tables for every funcref; wasmrt's
   64-bit encoding (§ 3) keeps references as they are. The charge already says 8.
