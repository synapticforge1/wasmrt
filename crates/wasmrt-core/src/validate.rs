//! Type validation of a decoded module (WebAssembly spec §3, Appendix "Validation
//! Algorithm": an abstract operand-value stack + a control-frame stack, with a bottom
//! `unknown` type for stack-polymorphic / unreachable code).
//!
//! Ported from wazmrt `src/validate.zig` (T4, completed in v0.7.0). **Coverage is now the
//! whole language wasmrt executes:** control flow, calls, parametric/variable/reference ops,
//! tables, bulk memory, loads/stores/numeric, **SIMD** (the `0xFD` family), **threads/atomics**
//! (`0xFE`), **WasmGC** (struct/array objects, `i31`, casts, cast-branches), and **exception
//! handling** (both the `try_table` and legacy encodings) — plus module-level checks
//! (const-exprs, elements, data, limits, tags, exports, start) and the `C.refs`
//! (undeclared-function-reference) rule.
//!
//! Two deliberate refusals remain, both matching the frozen oracle: `delegate` (its label
//! routing is unimplementable against the interpreter — see the arm) and any atomic
//! sub-opcode outside the defined set. Both reject loudly
//! ([`ValidateError::UnsupportedValidation`]) — never silent-accept — so "the validator
//! accepted it" stays a trustworthy promise.
//!
//! **Proposal gating (T8):** [`validate_with_features`] additionally refuses any construct
//! whose proposal the engine was configured to reject ([`crate::features::Features`]).
//! Gating happens *here*, at validation, never at execution, so nothing part-way checked
//! reaches the interpreter. Plain [`validate`] enables everything and is unaffected.
//!
//! `validate` does not mutate the module; it decodes each body to IR and type-checks it.

use alloc::collections::BTreeSet;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use crate::features::{op_feature, simd_sub_feature, Feature, Features};
use crate::module::{Code, CompType, FuncType, Module, StorageType};
use crate::opcode::{self, HeapType, Imm, Instr, MemArg, Op, RefType};
use crate::reader::Reader;
use crate::types::{DecodeError, RefHeap, ValType};

type V = ValType;

/// Cap on control nesting. Every `push_ctrl` snapshots the whole local-init vector, so the
/// cost is depth × locals — a memory amplifier a tiny module could otherwise drive. 1024
/// is far above real code and matches the text parser's depth cap.
const MAX_CTRL_DEPTH: usize = 1024;

/// Cap on a function's locals (params + declared). The run-length local encoding lets a few
/// bytes ask for billions; read together with `MAX_CTRL_DEPTH` (the snapshot cost is their
/// product). 50 000 matches wasmtime's default.
pub const MAX_LOCALS: u64 = 50_000;

/// Errors from validation. `Decode` wraps a decode error (bodies are decoded to IR here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateError {
    Decode(DecodeError),
    CountMismatch,
    TypeMismatch,
    StackUnderflow,
    StackHeightMismatch,
    ControlUnderflow,
    UnknownLabel,
    MismatchedElse,
    UndefinedLocal,
    UninitializedLocal,
    NestingTooDeep,
    TooManyLocals,
    UndefinedGlobal,
    ImmutableGlobal,
    UndefinedFunc,
    UndeclaredFuncRef,
    UndefinedType,
    UndefinedTag,
    InvalidTag,
    /// A legacy `catch`/`catch_all` whose enclosing opener is not a `try` (EH).
    MismatchedCatch,
    /// A GC struct/array field index out of range.
    UndefinedField,
    /// A `struct.set` / `array.set` on an immutable field.
    ImmutableField,
    InvalidLimits,
    /// A custom-descriptors `describes`/`descriptor` link that is not a well-formed pair: outside
    /// the rec group, not pointing back, a forward `describes`, or on a non-struct type.
    InvalidDescriptor,
    /// A memory's custom page size is representable but not one the proposal allows — only
    /// 1 byte (`2^0`) and 64 KiB (`2^16`) are (custom-page-sizes).
    InvalidPageSize,
    DuplicateExport,
    UndefinedTable,
    UndefinedElem,
    UndefinedData,
    InvalidStartFunction,
    ConstantExpressionRequired,
    InvalidAlignment,
    MissingMemory,
    InvalidMemArgOffset,
    /// A construct the validator refuses to type-check. Loud by design — never a silent
    /// accept, so "the validator accepted it" stays a trustworthy promise.
    ///
    /// It no longer means "not yet ported": the SIMD / atomics / GC / EH arms it originally
    /// covered all landed in v0.7.0. Today it has exactly two uses:
    ///
    /// 1. **A deliberate refusal** — `delegate`, whose label routing the interpreter cannot
    ///    execute correctly and which the frozen oracle also rejects.
    /// 2. **An immediate-shape guard** — the decoder produced an immediate this opcode can
    ///    never carry (`let Imm::BrTable(..) = … else`). Unreachable through
    ///    `decode_body`, and refused rather than assumed away.
    UnsupportedValidation,
    /// A type declares a supertype it does not actually subtype (§3.4.5): a different composite
    /// kind, an incompatible field or signature, or a supertype that is **final**.
    ///
    /// Its own variant rather than `TypeMismatch` because the two are found at different stages and
    /// mean different things to whoever reads the error — this one is a malformed type *hierarchy*,
    /// not an ill-typed instruction.
    SubType,
    /// The module uses a proposal this engine was configured to reject
    /// ([`crate::features::Features`]). Carries the proposal so an embedder can say which.
    FeatureDisabled(Feature),
    /// 🆕 3.0.0 (review I1): a byte that must be `0x00` without the proposal that would give it a
    /// meaning — `call_indirect`'s table index without reference-types, `memory.size` /
    /// `memory.grow`'s memory index without multi-memory. Reported AT that byte, in wasmtime's words.
    ZeroByteExpected,
    /// 🆕 3.0.0 (review I1, sibling B): a memarg's flags carry bit `0x40` ("a memory index follows")
    /// without multi-memory. Reported at the flags byte, in wasmtime's words.
    MemopReservedFlags,
}

impl From<DecodeError> for ValidateError {
    fn from(e: DecodeError) -> Self {
        ValidateError::Decode(e)
    }
}

impl fmt::Display for ValidateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidateError::Decode(e) => write!(f, "decode error during validation: {e}"),
            ValidateError::FeatureDisabled(x) => {
                write!(f, "invalid module: uses the disabled proposal `{x}`")
            }
            ValidateError::ZeroByteExpected => write!(f, "invalid module: zero byte expected"),
            ValidateError::MemopReservedFlags => {
                write!(f, "invalid module: malformed memop: reserved flags bits set")
            }
            other => write!(f, "invalid module: {other:?}"),
        }
    }
}

impl core::error::Error for ValidateError {}

/// A validation result.
pub type ValidateResult<T> = core::result::Result<T, ValidateError>;

/// Validate an entire module against **every** proposal wasmrt implements.
///
/// Equivalent to [`validate_with_features`] with [`Features::all`] — the pre-T8 behaviour,
/// and what the CLI, the `.wast` runner and the assembler's tests use.
pub fn validate(module: &Module) -> ValidateResult<()> {
    validate_with_features(module, &Features::all())
}

/// Validate an entire module, rejecting any proposal disabled in `features`. Returns on the
/// first error.
///
/// Gating happens **here**, at validation, and never at execution: a module that names a
/// disabled proposal is simply invalid, so nothing half-checked reaches the interpreter.
/// With [`Features::all`] every gate below is a no-op, which is why enabling this cost the
/// spec-suite numbers nothing.
pub fn validate_with_features(module: &Module, features: &Features) -> ValidateResult<()> {
    let funcs = Funcs::new(module);
    let refs = module_checks(module, features, None, &funcs)?;
    // Function bodies last, so `refs` is complete before any body's C.refs check.
    for (n, (&type_index, code)) in module.functions.iter().zip(&module.code).enumerate() {
        let ft = module.func_sig_ref(type_index).ok_or(ValidateError::UndefinedType)?;
        validate_function(module, ft, code, Some(&refs), &funcs, features).map_err(|e| {
            // Attach WHICH function failed. A bare `TypeMismatch` for a 900-line module is a
            // diagnosis problem, not a verdict problem: localizing T9a#9's fixture by hand — to
            // defined function #6 of 19 — is what turned "our type-checker is wrong" into "the
            // module is ill-typed and both validators agree".
            located(e, module.imported_func_count() + n as u32)
        })?;
    }
    data_checks(module, features, None, &funcs)
}

/// Each function's type, by function index (imports first), and how `ref.func` types it: built once per
/// module, so a `call` costs an index. ⚠️ It walked the imports and cloned the type for each (W5,
/// 2026-11-25): 20,000 imports and 200,000 calls took **5.3 s** to validate, wasm-tools 0.10 s — quadratic
/// in two counts the guest chooses, paid before anything runs.
pub(crate) struct Funcs<'a> {
    sig: Vec<Option<&'a FuncType>>,
    /// The type index it was declared with (`None`: an import that names none), and whether `ref.func`
    /// of it is exact (a defined function's is; an import's only if it was declared exact).
    decl: Vec<(Option<u32>, bool)>,
}

impl<'a> Funcs<'a> {
    pub(crate) fn new(module: &'a Module) -> Funcs<'a> {
        let n = module.imports.len() + module.functions.len();
        let mut sig = Vec::with_capacity(n);
        let mut decl = Vec::with_capacity(n);
        for imp in &module.imports {
            if let crate::module::Extern::Func(ft) = &imp.ty {
                sig.push(Some(ft));
                decl.push((imp.func_type_index, imp.exact));
            }
        }
        for &ti in &module.functions {
            sig.push(module.func_sig_ref(ti));
            decl.push((Some(ti), true));
        }
        Funcs { sig, decl }
    }

    /// Function `f`'s type, if `f` is a function (as [`Module::func_type`], borrowed).
    fn sig(&self, f: u32) -> Option<&'a FuncType> {
        self.sig.get(f as usize).copied().flatten()
    }

    /// As [`Module::declared_func_type_index`] and [`Module::func_ref_is_exact`].
    fn decl(&self, f: u32) -> (Option<u32>, bool) {
        self.decl.get(f as usize).copied().unwrap_or((None, false))
    }
}

/// Where a just-parsed module's entities begin, and its bytes: the offsets at which wasmtime reports a
/// module-level refusal (W5, 2026-11-25). `None` for a [`Module`] that was not just parsed, whose
/// refusals then carry their words but no offset.
pub(crate) struct At<'a> {
    pub(crate) pos: &'a crate::module::Positions,
    pub(crate) bytes: &'a [u8],
}

/// Note a module-level refusal's offset, where it is known.
fn mark(at: Option<usize>) {
    if let Some(p) = at {
        note_offset(u32::try_from(p).unwrap_or(u32::MAX));
    }
}

/// The offset just past the LEB128 number that begins at `p` (an element segment's item, read again for
/// its position).
fn past_leb(bytes: &[u8], p: usize) -> usize {
    let mut q = p;
    while bytes.get(q).is_some_and(|b| b & 0x80 != 0) {
        q += 1;
    }
    q + 1
}

/// Everything [`validate_with_features`] checks outside the function bodies and the data segments, in
/// wasmtime's order — the sections': tables, memories, tags, globals, exports, start, elements (W5);
/// returns the module's C.refs (the functions a body may name in `ref.func`). Run BEFORE any body, as
/// wasmtime validates each section before the code section after it; the data segments come after the
/// bodies ([`data_checks`]), as the data section does. `at`: where the module's entities begin; `funcs`:
/// [`Funcs::new`] of `module`.
pub(crate) fn module_checks(
    module: &Module,
    features: &Features,
    at: Option<&At<'_>>,
    funcs: &Funcs<'_>,
) -> ValidateResult<Vec<bool>> {
    // Cleared on ENTRY, not on success: every failure below this point that is not inside a
    // function body must report "no location" rather than inherit the previous module's.
    reset_failure();

    if module.functions.len() != module.code.len() {
        return Err(ValidateError::CountMismatch);
    }

    check_module_features(module, features)?;
    check_decode_limits(module)?;
    check_type_index_scope(module)?;
    check_descriptor_links(module)?;
    check_declared_subtyping(module)?;

    // C.refs (§3.4.10, "undeclared function reference"): a `ref.func x` inside a function
    // body is well-typed only if `x` also occurs outside the code section. Populate from
    // the module-level structures, then consult it in the body validator.
    let n_funcs = module.imported_func_count() as usize + module.functions.len();
    let mut refs = vec![false; n_funcs];
    for e in &module.exports {
        if e.ty.kind() == crate::types::ExternKind::Func && (e.index as usize) < n_funcs {
            refs[e.index as usize] = true;
        }
    }
    // ⚠️ **`start` is NOT one of them.** §3.5.16 builds `C.refs` from globals, exports, element
    // segments and declarative elements — the places a *reference to* a function is produced.
    // The start function is CALLED, not referenced, so `(module (start $f) (func $f (drop
    // (ref.func $f))))` is invalid, and `ref_func.wast` says so. Listing it here made the module
    // validate: an accept-invalid, and the rule it broke is the whole point of `C.refs`.
    // wasmtime 47 agrees, offset for offset.

    let pos = at.map(|a| a.pos);
    let n_imported_globals = (module.globals.len() - module.global_inits.len()) as u32;
    let all_globals = module.globals.len() as u32;
    let min_over_max = || say(|| "size minimum must not be greater than maximum".into());

    // Limits (§3.2.5): min <= max, each bounded by the type ceiling — each refusal at the table's or
    // memory's entry, in wasmparser's order (its `check_limits` first).
    for (i, tt) in module.tables.iter().enumerate() {
        let entry = pos.and_then(|p| p.tables.get(i).copied());
        let here = || mark(entry.map(|e| e.0));
        // §3.2.4: a table type's element type is a REFERENCE type. The decoder refuses a numeric
        // one as malformed (§5.3.9, `read_table_type`) — this is the second stage, for a [`Module`]
        // nobody decoded: the fields are public, and a `v128`-element table type-checks its way
        // through `table.get`/`table.set` and hands the guest the engine's null sentinel.
        if !tt.element.is_ref() {
            here();
            return Err(ValidateError::TypeMismatch);
        }
        if let Some(mx) = tt.limits.max
            && tt.limits.min > mx {
                here();
                min_over_max();
                return Err(ValidateError::InvalidLimits);
            }
        // Limits are decoded as u64 whatever the index type, so a 32-bit table's bounds must be
        // held to 32 bits here — wasm-tools: "table size must be at most 0xffffffff entries".
        let ceiling = if tt.limits.is64 { u64::MAX } else { u64::from(u32::MAX) };
        if tt.limits.min > ceiling || tt.limits.max.is_some_and(|mx| mx > ceiling) {
            here();
            say(|| alloc::format!("table size must be at most {ceiling:#x} entries"));
            return Err(ValidateError::InvalidLimits);
        }
        // A table's initializer expression must produce its element type (function-references).
        //
        // ⚠️⚠️ **Only the IMPORTED globals are in scope here, and the reason is section order,
        // not index order.** The table section is decoded *before* the global section, so when
        // this expression is read no defined global exists yet — `(table $t 10 funcref
        // (global.get $g))` naming a defined `$g` is "unknown global" (`global.wast`), and
        // wasmtime 47 refuses it with that exact wording. This passed `all_globals` with the
        // comment "a table is defined after every global in the index space", which is true and
        // is about the wrong ordering: what a constant expression can see is decided by what has
        // been DECLARED before it, and the three const-expr sites disagree for that reason —
        // table init: imports only; a global initializer: imports + earlier defined globals;
        // elem/data: all of them.
        if let Some(expr) = &tt.init {
            validate_const_expr(
                module,
                expr,
                tt.element,
                n_imported_globals,
                Some(&mut refs),
                features,
                funcs,
                entry.and_then(|e| e.1),
            )?;
        }
    }
    for (i, mt) in module.memories.iter().enumerate() {
        let here = || mark(pos.and_then(|p| p.mems.get(i).copied()));
        if let Some(mx) = mt.limits.max
            && mt.limits.min > mx {
                here();
                min_over_max();
                return Err(ValidateError::InvalidLimits);
            }
        // custom-page-sizes: only 1 byte and 64 KiB. (An exponent that is not a size at all was
        // refused by the decoder as malformed.)
        let e = mt.page_size_log2();
        if e != 0 && e != crate::module::DEFAULT_PAGE_SIZE_LOG2 {
            here();
            say(|| "invalid custom page size".into());
            return Err(ValidateError::InvalidPageSize);
        }
        // The ceiling depends on the page size — the one rule `memory.grow` also applies.
        let ceiling = crate::module::max_pages(mt.limits.is64, e);
        if mt.limits.min > ceiling || mt.limits.max.is_some_and(|mx| mx > ceiling) {
            here();
            say(|| alloc::format!("memory size must be at most {ceiling:#x} {}-byte pages", 1u64 << e));
            return Err(ValidateError::InvalidLimits);
        }
        // A shared memory must declare a max.
        if mt.limits.shared && mt.limits.max.is_none() {
            here();
            say(|| "shared memory must have maximum size".into());
            return Err(ValidateError::InvalidLimits);
        }
    }

    // Tag types (§3.2, EH): a tag's type must be `[t1*] -> []`.
    //
    // ⚠️ IMPORTED tags too. `module.tags` holds only the DEFINED ones, so
    // `(import "" "" (tag (result i32)))` was never checked here — `tag.wast` asserts it is
    // invalid, and while imported tags could not link at all the module failed later, at the link:
    // the right verdict from the wrong stage.
    let n_tags = module.imported_tag_count() + module.tags.len() as u32;
    for i in 0..n_tags {
        let ft = module.tag_type(i).ok_or(ValidateError::UndefinedType)?;
        if !ft.results.is_empty() {
            return Err(ValidateError::InvalidTag);
        }
    }

    // Global init const-exprs: each must produce exactly the declared type. Defined globals
    // occupy the tail of the global space.
    for (i, init_expr) in module.global_inits.iter().enumerate() {
        let self_index = n_imported_globals + i as u32;
        let expected = module.globals[self_index as usize].content;
        let init_at = pos.and_then(|p| p.global_inits.get(i).copied());
        validate_const_expr(module, init_expr, expected, self_index, Some(&mut refs), features, funcs, init_at)?;
    }

    // Export names must be pairwise distinct (§3.4.10).
    //
    // ⚠️⚠️ Written as a pairwise loop, this is O(n²) over a GUEST-CONTROLLED count, and the cost
    // is paid before anything executes: a 1.1 MB module with 128,000 exports took **11.9 s** to
    // validate here against wasm-tools' 0.13 s, and the curve is quadratic (64,000 → 3.2 s). That
    // is a denial of service reachable from a module that is otherwise entirely valid. A set
    // makes it O(n log n) — 128,000 exports now costs no more than reading them.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (i, e) in module.exports.iter().enumerate() {
        if !seen.insert(e.name.as_str()) {
            mark(pos.and_then(|p| p.exports.get(i).copied()));
            say(|| alloc::format!("duplicate export name `{}` already defined", e.name));
            return Err(ValidateError::DuplicateExport);
        }
    }

    // Start function (§3.5.5): a defined/imported function of type [] → [], refused at the section.
    if let Some(si) = module.start {
        let here = || mark(pos.map(|p| p.start));
        let Some(ft) = funcs.sig(si) else {
            here();
            say(|| alloc::format!("unknown function {si}: func index out of bounds"));
            return Err(ValidateError::UndefinedFunc);
        };
        if !ft.params.is_empty() || !ft.results.is_empty() {
            here();
            say(|| "invalid start function type".into());
            return Err(ValidateError::InvalidStartFunction);
        }
    }

    // Element segments, each as wasmparser checks one: its table, its type against the table's, its
    // offset, then its items.
    for (k, elem) in module.elements.iter().enumerate() {
        let ep = pos.and_then(|p| p.elems.get(k));
        let seg = || mark(ep.map(|e| e.at));
        if elem.mode == crate::module::ElementMode::Active {
            let ti = elem.table_index as usize;
            if ti >= module.tables.len() {
                seg();
                say(|| alloc::format!("unknown table {ti}: table index out of bounds"));
                return Err(ValidateError::UndefinedTable);
            }
            let tet = module.tables[ti].element;
            // §3.5.9: the segment's element type must be a SUBTYPE of the table's, which
            // is directional and does care about nullability.
            //
            // This used to compare families with nullability normalized away. That was
            // harmless only because a non-nullable table element type could not occur —
            // the decoder rejected the `0x40` table-with-initializer form outright. Once
            // that form decodes (2026-08-06), `(table 1 (ref func))` is expressible and a
            // nullable `funcref` segment must no longer satisfy it.
            //
            // (No words: wasmparser names the two types by its `ty_to_str`, whose spelling of every
            // reference type is not proven to be `wat_name`'s.)
            if !subtype_of(module, elem.elem_type, tet) {
                seg();
                return Err(ValidateError::TypeMismatch);
            }
            // The offset produces the TABLE's index type — `i64` on a 64-bit table
            // (table64), `i32` otherwise. Exactly the rule the data-segment loop
            // already applied for memory64; hardcoding `i32` here is what made
            // `(elem (table $t) (i64.const 1) …)` a TypeMismatch and took every assertion
            // in `table_get64.wast` / `table_set64.wast` with it.
            let off_ty = if module.tables[ti].limits.is64 { V::I64 } else { V::I32 };
            validate_const_expr(module, &elem.offset_expr, off_ty, all_globals, None, features, funcs, ep.map(|e| e.offset_expr))?;
        }
        // Each item's offset: just past the items' count, then item by item.
        let mut item_at = at.zip(ep).map(|(a, e)| past_leb(a.bytes, e.items));
        for &fi in &elem.funcs {
            if funcs.sig(fi).is_none() {
                mark(item_at);
                say(|| alloc::format!("unknown function {fi}: func index out of bounds"));
                return Err(ValidateError::UndefinedFunc);
            }
            if (fi as usize) < n_funcs {
                refs[fi as usize] = true; // a segment entry declares the function
            }
            item_at = at.zip(item_at).map(|(a, p)| past_leb(a.bytes, p));
        }
        for ex in &elem.exprs {
            // ⚠️ Every global, not just the imported ones. An element segment is decoded AFTER
            // the global section, so a `global.get` in one of its item expressions can name a
            // *defined* global — `global.wast`'s definition-order module does exactly that
            // (`(elem (table $t) (global.get $g3) funcref (global.get $gf))`) and was refused.
            // The segment's OFFSET expression above already used `all_globals`; the item
            // expressions did not, and the two are read from the same section.
            validate_const_expr(module, ex, elem.elem_type, all_globals, Some(&mut refs), features, funcs, item_at)?;
            item_at = item_at.map(|p| p + ex.len());
        }
    }
    Ok(refs)
}

/// The data segments' checks, which wasmtime makes after the function bodies (the data section follows
/// the code section): an active segment targets an existing memory — refused at the segment — and its
/// offset const-expr produces the memory's index type (memory64: i64, else i32).
pub(crate) fn data_checks(module: &Module, features: &Features, at: Option<&At<'_>>, funcs: &Funcs<'_>) -> ValidateResult<()> {
    let all_globals = module.globals.len() as u32;
    for (k, seg) in module.data.iter().enumerate() {
        if !seg.active {
            continue;
        }
        let dp = at.and_then(|a| a.pos.data.get(k).copied());
        let mi = seg.mem_index as usize;
        if mi >= module.memories.len() {
            mark(dp.map(|d| d.0));
            say(|| alloc::format!("unknown memory {mi}: memory index out of bounds"));
            return Err(ValidateError::MissingMemory);
        }
        let off_ty = if module.memories[mi].limits.is64 {
            V::I64
        } else {
            V::I32
        };
        validate_const_expr(module, &seg.offset_expr, off_ty, all_globals, None, features, funcs, dp.map(|d| d.1))?;
    }
    Ok(())
}

/// Where the last validation failure was, and what it was about.
///
/// **Shaped to match wasmtime**, which is the standard this project holds itself to on diagnostics
/// as well as behaviour. For the module `(func (result i32) i64.const 1)` wasmtime 47 says:
///
/// ```text
/// Invalid input WebAssembly code at offset 33: type mismatch: expected i32, found i64
/// ```
///
/// So a useful report needs three things a bare error variant cannot carry: **where** in the module,
/// **what was expected**, and **what was found**.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FailureSite {
    /// Index in the function index space (imports included), if the failure was inside a body.
    pub func_index: Option<u32>,
    /// Byte offset **from the start of the module** of the instruction that failed — the same
    /// number, and the same origin, that wasmtime prints.
    pub offset: Option<u32>,
    /// For a type mismatch: what the instruction required, and what was actually on the stack.
    pub expected: Option<V>,
    pub found: Option<V>,
}

// A thread-local rather than a change to `ValidateError`: the error type is `Copy`, is matched
// exhaustively in several places, and crosses the C ABI, so widening it to carry a payload would be
// a breaking change for a diagnostic. `validate` is not re-entrant across threads in any caller,
// and a stale value can only make a *later* failure's location wrong, never a success look failed.
#[cfg(feature = "std")]
std::thread_local! {
    // The initializer IS `const { … }`; clippy 0.1.100 (nightly 2026-08-31) flags it regardless.
    #[allow(clippy::missing_const_for_thread_local)]
    static SITE: core::cell::Cell<FailureSite> = const { core::cell::Cell::new(FailureSite {
        func_index: None, offset: None, expected: None, found: None,
    }) };
}

/// Record which function a failure came from. Called as the error leaves the per-body loop.
#[cfg(feature = "std")]
pub(crate) fn located(e: ValidateError, func_index: u32) -> ValidateError {
    SITE.with(|c| {
        let mut s = c.get();
        s.func_index = Some(func_index);
        c.set(s);
    });
    e
}

#[cfg(not(feature = "std"))]
pub(crate) fn located(e: ValidateError, _func_index: u32) -> ValidateError {
    e
}

/// Record the absolute module offset of the instruction that failed.
///
/// Set at the **innermost** point that knows it and never overwritten on the way out, so a nested
/// helper's position wins over the enclosing instruction's — which is what makes the offset point at
/// the operand that was actually wrong.
#[cfg(feature = "std")]
fn note_offset(offset: u32) {
    SITE.with(|c| {
        let mut s = c.get();
        if s.offset.is_none() {
            s.offset = Some(offset);
        }
        c.set(s);
    });
}

#[cfg(not(feature = "std"))]
fn note_offset(_offset: u32) {}

/// Record the two types of a mismatch, at the one place that knows both.
#[cfg(feature = "std")]
fn note_types(expected: V, found: V) {
    SITE.with(|c| {
        let mut s = c.get();
        s.expected = Some(expected);
        s.found = Some(found);
        c.set(s);
    });
}

#[cfg(not(feature = "std"))]
fn note_types(_expected: V, _found: V) {}

// wasmtime's words for the most recent failure, written where it was found (3.0.0). The first
// writer wins: an error is noted where it arises, and the frames it passes through on its way out
// must not overwrite it with a vaguer one.
#[cfg(feature = "std")]
std::thread_local! {
    static WORDS: core::cell::RefCell<Option<alloc::string::String>> = const { core::cell::RefCell::new(None) };
}

/// Note wasmtime's words for this failure, unless a more precise note was made first.
#[cfg(feature = "std")]
fn say(words: impl FnOnce() -> alloc::string::String) {
    WORDS.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_none() {
            *w = Some(words());
        }
    });
}

#[cfg(not(feature = "std"))]
fn say(_words: impl FnOnce() -> alloc::string::String) {}

/// Forget the last failure's site and words: a new judgement begins (`module_checks`, `module::parse`), and
/// nothing it does not itself note may be read back as its own (review note, 2026-11-24).
pub(crate) fn reset_failure() {
    #[cfg(feature = "std")]
    {
        SITE.with(|c| c.set(FailureSite::default()));
        WORDS.with(|w| *w.borrow_mut() = None);
    }
}

/// The most recent [`validate`] failure in wasmtime's words, when wasmrt knows them — 🆕 3.0.0:
/// `type mismatch: expected i32 but nothing on stack`, `unknown table 3: table index out of bounds`.
/// The words follow wasmparser 0.263 (the validator wasmtime uses), so a message from either tool can
/// be read as the other's. `None` after a success, for a failure that has no such words yet (its
/// [`ValidateError`] then says what it is), and in a `no_std` build. Read with
/// [`last_failure_site`], which gives the offset.
#[must_use]
pub fn last_failure_message() -> Option<alloc::string::String> {
    #[cfg(feature = "std")]
    return WORDS.with(|w| w.borrow().clone());
    #[cfg(not(feature = "std"))]
    None
}

/// Everything known about the most recent [`validate`] failure — see [`FailureSite`].
///
/// Valid only until the next `validate` call on this thread, and all-`None` after a success.
/// `no_std` builds always report `None`s: the record costs a thread-local, and a freestanding
/// embedder has nowhere to print it.
#[must_use]
pub fn last_failure_site() -> FailureSite {
    #[cfg(feature = "std")]
    {
        SITE.with(core::cell::Cell::get)
    }
    #[cfg(not(feature = "std"))]
    {
        FailureSite::default()
    }
}

/// An invalid module's refusal with WHERE it is, **shaped to match wasmtime**, as the `wasmrt` CLI prints it
/// (🆕 letter C71, C1: moved here from the CLI so an embedder gets the same words). wasmtime 47 on
/// `(func (result i32) i64.const 1)`:
///
/// ```text
/// Invalid input WebAssembly code at offset 33: type mismatch: expected i32, found i64
/// ```
///
/// and this gives `invalid module at offset 33 (function 0): type mismatch: expected i32, found i64`: the byte
/// offset in decimal from the start of the module (wasmtime's origin), the function index (ours to add: it is
/// what makes a twenty-body module tractable), then wasmparser's words where the validator knows them. Anything
/// not recorded is omitted rather than guessed. Reads [`last_failure_site`] and [`last_failure_message`], so call
/// it on the thread that got `e`, before validating anything else.
#[must_use]
pub fn failure_report(e: &ValidateError) -> alloc::string::String {
    use alloc::string::ToString;
    let site = last_failure_site();
    let mut s = alloc::string::String::from("invalid module");
    if let Some(off) = site.offset {
        s.push_str(&alloc::format!(" at offset {off}"));
    }
    if let Some(i) = site.func_index {
        s.push_str(&alloc::format!(" (function {i})"));
    }
    if let Some(words) = last_failure_message() {
        s.push_str(": ");
        s.push_str(&words);
        return s;
    }
    match (site.expected, site.found) {
        (Some(exp), Some(found)) => s.push_str(&alloc::format!(": type mismatch: expected {exp:?}, found {found:?}")),
        // `ValidateError`'s Display already leads with "invalid module: "; say it once.
        _ => {
            let msg = e.to_string();
            s.push_str(": ");
            s.push_str(msg.strip_prefix("invalid module: ").unwrap_or(&msg));
        }
    }
    s
}

/// The function index the most recent [`validate`] failure occurred in — [`last_failure_site`]'s
/// `func_index`, kept as its own function because that is the common case.
#[must_use]
pub fn last_failure_func_index() -> Option<u32> {
    last_failure_site().func_index
}

/// Reject a value type whose proposal is disabled.
fn gate_val_type(v: V, features: &Features) -> ValidateResult<()> {
    match crate::features::val_type_unmet(v, features) {
        Some(f) => Err(ValidateError::FeatureDisabled(f)),
        None => Ok(()),
    }
}

/// Reject `f` if it is `Some` and disabled. The single spelling of the gate, so every call
/// site produces the same error.
fn gate(f: Option<Feature>, features: &Features) -> ValidateResult<()> {
    match f {
        Some(x) if !features.has(x) => Err(ValidateError::FeatureDisabled(x)),
        _ => Ok(()),
    }
}

/// A type definition may name only types declared **before it**, plus the members of its own rec
/// group (§3.5.16) — never a type defined later.
///
/// ⚠️ **The types being *present in the module* is not the question.** `(module (type (func (param
/// (ref 1)))) (type (func)))` has both types, and was accepted; the rule is about SCOPE, and the
/// scope ends at the current rec group. That is also why the two halves cannot be checked by one
/// bound: a rec group's members may refer to each other freely (a linked list needs it), so the
/// limit is the group's END, not the type's own index. `type-rec.wast` and
/// `type-equivalence.wast` each pin one shape of this.
///
/// A type not covered by any recorded group is treated as its own singleton, which is exactly what
/// the spec says a type written without `(rec …)` is — so a hand-built [`Module`] with no
/// `rec_groups` gets the same rule rather than no rule.
fn check_type_index_scope(module: &Module) -> ValidateResult<()> {
    // `limit[i]` is one past the last type index `i` may name.
    let mut limit: Vec<u32> = (0..module.comp_types.len() as u32).map(|i| i + 1).collect();
    for &(start, len) in &module.rec_groups {
        let end = start.saturating_add(len);
        for slot in limit.iter_mut().skip(start as usize).take(len as usize) {
            *slot = end;
        }
    }
    for (i, ct) in module.comp_types.iter().enumerate() {
        let end = limit[i];
        let in_scope = |t: &V| !t.is_concrete() || t.concrete_index() < end;
        let ok = match ct {
            CompType::Func(ft) => ft.params.iter().chain(&ft.results).all(in_scope),
            CompType::Struct(fs) => fs.iter().all(|f| in_scope(&f.storage.unpacked())),
            CompType::Array(f) => in_scope(&f.storage.unpacked()),
        };
        if !ok {
            return Err(ValidateError::UndefinedType);
        }
    }
    Ok(())
}

/// The two decode limits that bound what comes AFTER decoding (letter C62): the memory count, which
/// bounds instantiation, and the subtype depth, which bounds every subtype question validation and
/// execution ask. The decoder refuses both in wasmtime's words and offsets; this is for a `Module` nobody
/// decoded (its fields are public; the `.wat` builder makes them), with the decoder's own errors. The
/// other decode limits bound the decoder's memory, which a hand-built module has already spent.
fn check_decode_limits(module: &Module) -> ValidateResult<()> {
    let memories = module.imported_memory_count() as usize + module.memories.len();
    if memories > crate::limits::MEMORIES {
        let limit = crate::limits::MEMORIES as u32;
        return Err(ValidateError::Decode(DecodeError::LimitExceeded { what: "memories", limit }));
    }
    // Depth by index order: a supertype not before its subtype is the decoder's refusal too.
    let mut depth: Vec<u32> = Vec::with_capacity(module.supertypes.len());
    for (i, sup) in module.supertypes.iter().enumerate() {
        let d = match *sup {
            None => 0,
            Some(s) if (s as usize) < i => depth[s as usize] + 1,
            Some(_) => return Err(ValidateError::Decode(DecodeError::SupertypeNotBefore)),
        };
        if d > crate::limits::SUBTYPE_DEPTH {
            return Err(ValidateError::Decode(DecodeError::SubtypeTooDeep { depth: d }));
        }
        depth.push(d);
    }
    Ok(())
}

/// Every declared supertype must actually be one (§3.4.5) — and must be open to being one.
///
/// wasmrt had **no** check here: `module.supertypes` was populated at decode and then only ever
/// walked by `Module::is_subtype`, which trusts it. So a module could declare any type as the
/// supertype of any other and the whole reference-subtyping story would rest on a lie —
/// `type-subtyping.wast` measured **21 invalid modules accepted** on exactly this. Two independent
/// rules, and a module can break either:
///
/// 1. **Finality.** A type is final unless declared `(sub …)` (`0x50`); `0x4f` is `sub final` and a
///    bare composite type is shorthand for `sub final ϵ`. A final type cannot be extended.
/// 2. **Structural matching.** The subtype's composite type must match the supertype's: same kind,
///    functions contravariant in parameters and covariant in results, structs extending by appending
///    fields, and each shared field matching per [`field_matches`].
fn check_declared_subtyping(module: &Module) -> ValidateResult<()> {
    // The decoder refuses every one of these at the type's rec group, in wasm-tools' words
    // (`module::check_rec_group`). This stays for a `Module` nobody decoded — its fields are public —
    // and asks the same two questions, so the rules have one definition.
    for (i, sup) in module.supertypes.iter().enumerate() {
        let Some(s) = *sup else { continue };
        let s = s as usize;
        // The decoder already refuses a forward or self supertype, so `s < i` holds and this cannot
        // walk in a circle — but read it out of the module rather than assuming, because
        // `Module`'s fields are public and `validate` may be handed one nobody decoded.
        if module.comp_types.get(i).is_none() || module.comp_types.get(s).is_none() {
            return Err(ValidateError::UndefinedType);
        }
        if super_fault(module, &module.comp_types, &module.type_finals, i, s).is_some()
            || descriptor_fault(module, &module.type_links, i, s).is_some()
        {
            return Err(ValidateError::SubType);
        }
    }
    Ok(())
}

/// The type questions the subtype rules ask, answered by a decoded [`Module`] or — while its type
/// section is still being read — by the decoder's own view of the types so far.
pub(crate) trait TypeSpace {
    /// Is type `a` a (reflexive, transitive) declared subtype of type `b`?
    fn is_subtype(&self, a: u32, b: u32) -> bool;
    /// Are types `a` and `b` the same type (canonically)?
    fn types_equal(&self, a: u32, b: u32) -> bool;
}

impl TypeSpace for Module {
    fn is_subtype(&self, a: u32, b: u32) -> bool {
        Module::is_subtype(self, a, b)
    }
    fn types_equal(&self, a: u32, b: u32) -> bool {
        Module::types_equal(self, a, b)
    }
}

/// Why a declared supertype, or a custom-descriptors link, is refused, in wasmparser 0.263's words
/// (`check_subtype` and `check_descriptors`, which wasm-tools 1.263 and wasmtime report at the type's
/// rec group).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SubtypeFault {
    /// The supertype is final: declared `sub final`, or a bare composite type.
    FinalSuper,
    /// The composite types do not match (§3.4.5).
    Mismatch,
    /// The supertype has a descriptor and the subtype has none.
    DescriptorMissing,
    /// Both have descriptors, and the subtype's is not a subtype of the supertype's.
    DescriptorMismatch,
    /// The supertype describes a type and the subtype describes none.
    DescribesMissing,
    /// Both describe types, and the subtype's is not a subtype of the supertype's.
    DescribesMismatch,
    /// The subtype describes a type and the supertype describes none.
    DescribesExtra,
    /// A `descriptor` clause on a type that is not a struct.
    DescriptorOnNonStruct,
    /// A `describes` clause on a type that is not a struct.
    DescribesOnNonStruct,
    /// The type's descriptor does not describe it back.
    DescriptorUnmatched,
    /// The type it describes does not name it as its descriptor.
    DescribesUnmatched,
}

impl SubtypeFault {
    /// wasm-tools' words for the refusal.
    pub(crate) const fn words(self) -> &'static str {
        match self {
            SubtypeFault::FinalSuper => "sub type cannot have a final super type",
            SubtypeFault::Mismatch => "sub type must match super type",
            SubtypeFault::DescriptorMissing => "supertype of type without descriptor cannot have descriptor",
            SubtypeFault::DescriptorMismatch => {
                "supertype of described type must be described by supertype of descriptor"
            }
            SubtypeFault::DescribesMissing => "supertype of non-descriptor type cannot be a descriptor",
            SubtypeFault::DescribesMismatch => "supertype of descriptor does not match",
            SubtypeFault::DescribesExtra => "supertype of descriptor must be a descriptor",
            SubtypeFault::DescriptorOnNonStruct => "descriptor clause on non-struct type",
            SubtypeFault::DescribesOnNonStruct => "describes clause on non-struct type",
            SubtypeFault::DescriptorUnmatched => "descriptor with no matching describes",
            SubtypeFault::DescribesUnmatched => "describes with no matching descriptor",
        }
    }
}

/// Type `i`'s declared supertype `s` is refused if it is FINAL, then if the composite types do not
/// MATCH — wasm-tools' order. Both indices must be in `comp` and `finals` (an absent finality reads as
/// final: "we do not know it is open", and the safe reading of that is to refuse the extension).
pub(crate) fn super_fault<T: TypeSpace + ?Sized>(
    types: &T,
    comp: &[CompType],
    finals: &[bool],
    i: usize,
    s: usize,
) -> Option<SubtypeFault> {
    if finals.get(s).copied().unwrap_or(true) {
        return Some(SubtypeFault::FinalSuper);
    }
    match (comp.get(i), comp.get(s)) {
        (Some(sub), Some(sup)) if comp_type_matches(types, sub, sup) => None,
        _ => Some(SubtypeFault::Mismatch),
    }
}

/// custom-descriptors: a subtype must keep its supertype's descriptor relationships, and in the same
/// DIRECTION. Each rule is a case `descriptors.wast` asserts:
/// * the supertype has a descriptor: so must the subtype, and a SUBTYPE of that descriptor;
/// * the supertype describes a type: so must the subtype, describing a SUBTYPE of it;
/// * the subtype describes a type: the supertype must describe one too (and the rule above then
///   relates the two).
///
/// Only the subtype gaining a DESCRIPTOR its supertype lacks is allowed: the spec suite's
/// `descriptors.wast` asserts it valid, where wasm-tools 1.263 refuses it ("sub type with descriptor
/// must have super type with descriptor"; recorded in divergences.md).
pub(crate) fn descriptor_fault<T: TypeSpace + ?Sized>(
    types: &T,
    links: &[crate::module::TypeLinks],
    i: usize,
    s: usize,
) -> Option<SubtypeFault> {
    let own = links.get(i).copied().unwrap_or_default();
    let parent = links.get(s).copied().unwrap_or_default();
    if let Some(pd) = parent.descriptor {
        match own.descriptor {
            None => return Some(SubtypeFault::DescriptorMissing),
            Some(od) if !types.is_subtype(od, pd) => return Some(SubtypeFault::DescriptorMismatch),
            Some(_) => {}
        }
    }
    match (own.describes, parent.describes) {
        (None, Some(_)) => Some(SubtypeFault::DescribesMissing),
        (Some(ox), Some(px)) if !types.is_subtype(ox, px) => Some(SubtypeFault::DescribesMismatch),
        (Some(_), None) => Some(SubtypeFault::DescribesExtra),
        _ => None,
    }
}

/// custom-descriptors: a `descriptor` or `describes` clause only on a STRUCT (the descriptor clause
/// named first, as wasm-tools). The first of wasmparser's `check_descriptors` questions; the type's own
/// clauses only (its targets answer for theirs when their turn comes).
pub(crate) fn clause_kind_fault(comp: &[CompType], links: &[crate::module::TypeLinks], t: usize) -> Option<SubtypeFault> {
    let own = links.get(t).copied().unwrap_or_default();
    if matches!(comp.get(t), Some(CompType::Struct(_))) {
        return None;
    }
    if own.descriptor.is_some() {
        Some(SubtypeFault::DescriptorOnNonStruct)
    } else if own.describes.is_some() {
        Some(SubtypeFault::DescribesOnNonStruct)
    } else {
        None
    }
}

/// custom-descriptors: a type's descriptor must describe it back, and the type it describes must name
/// it as its descriptor — wasmparser's last two `check_descriptors` questions (asked after
/// [`descriptor_fault`]). NOT asked, by the spec: that the two have the same finality (wasm-tools 1.263
/// refuses a mismatch; `descriptors.wast` asserts it valid — divergences.md).
pub(crate) fn clause_match_fault(links: &[crate::module::TypeLinks], t: usize) -> Option<SubtypeFault> {
    let at = |x: u32| links.get(x as usize).copied().unwrap_or_default();
    let own = links.get(t).copied().unwrap_or_default();
    let me = Some(t as u32);
    if own.descriptor.is_some_and(|d| at(d).describes != me) {
        return Some(SubtypeFault::DescriptorUnmatched);
    }
    if own.describes.is_some_and(|x| at(x).descriptor != me) {
        return Some(SubtypeFault::DescribesUnmatched);
    }
    None
}

/// custom-descriptors: the descriptor type of `ti`, or `InvalidDescriptor` ("type without
/// descriptor") — the precondition of every `*_desc` instruction, decided in one place.
fn descriptor_of(module: &Module, ti: u32) -> ValidateResult<u32> {
    module.comp_types.get(ti as usize).ok_or(ValidateError::UndefinedType)?;
    module
        .type_links
        .get(ti as usize)
        .and_then(|l| l.descriptor)
        .ok_or(ValidateError::InvalidDescriptor)
}

/// The descriptor operand a desc-cast to `rt` takes: `(ref null (exact $d))` for an EXACT target —
/// only the exact descriptor proves an exact type — and `(ref null $d)` otherwise, where any subtype
/// of `$d` describes a subtype of the target. `rt` must name a concrete type WITH a descriptor.
fn desc_operand_type(module: &Module, rt: RefType) -> ValidateResult<V> {
    let (t, exact) = match rt.heap {
        HeapType::Concrete(t) => (t, false),
        HeapType::Exact(t) => (t, true),
        _ => return Err(ValidateError::InvalidDescriptor),
    };
    let d = descriptor_of(module, t)?;
    Ok(if exact {
        V::exact_ref(true, RefHeap::Struct, d)
    } else {
        V::concrete_ref(true, RefHeap::Struct, d)
    })
}

/// custom-descriptors: `struct.new` / `struct.new_default` may not allocate a type that HAS a
/// descriptor — such an object must be built with its descriptor (`struct.new_desc`), or it would exist
/// without the descriptor its type promises and `ref.get_desc` would have nothing true to return.
/// wasm-tools: "type with descriptor requires descriptor allocation". One check for the body and the
/// constant-expression copies of `struct.new`'s typing, so neither can drift.
fn check_plainly_allocatable(module: &Module, ti: u32) -> ValidateResult<()> {
    if module.type_links.get(ti as usize).is_some_and(|l| l.descriptor.is_some()) {
        return Err(ValidateError::InvalidDescriptor);
    }
    Ok(())
}

/// custom-descriptors: every `describes`/`descriptor` link names a STRUCT in the SAME rec group that
/// links BACK, and a `describes` never points forward. Otherwise the two types could disagree about
/// which one describes which, and `struct.new_desc` / `ref.get_desc` would read a descriptor of a type
/// the object's own type never agreed to.
fn check_descriptor_links(module: &Module) -> ValidateResult<()> {
    let group_of = |t: u32| {
        module
            .rec_groups
            .iter()
            .find(|&&(s, n)| t >= s && t < s + n)
            .copied()
            .unwrap_or((t, 1))
    };
    // The decoder asks these at each rec group, in wasm-tools' words (`module::check_rec_group`, with
    // the group and forward questions in its pre-scan); this stays for a `Module` nobody decoded, and
    // asks the clause questions through the same two functions.
    let (comp, links) = (&module.comp_types, &module.type_links);
    for (i, l) in links.iter().enumerate() {
        let t = i as u32;
        let elsewhere = |x: Option<u32>| x.is_some_and(|x| group_of(x) != group_of(t));
        if elsewhere(l.descriptor)
            || elsewhere(l.describes)
            || l.describes.is_some_and(|x| x >= t)
            || clause_kind_fault(comp, links, i).is_some()
            || clause_match_fault(links, i).is_some()
        {
            return Err(ValidateError::InvalidDescriptor);
        }
    }
    Ok(())
}

/// Does composite type `sub` match `sup` (§3.4.5)? The variance is the whole content of this
/// function, and getting a direction backwards is silent: it would accept a hierarchy that lets a
/// caller pass the wrong type to a `call_ref`.
fn comp_type_matches<T: TypeSpace + ?Sized>(module: &T, sub: &CompType, sup: &CompType) -> bool {
    match (sub, sup) {
        (CompType::Func(a), CompType::Func(b)) => {
            a.params.len() == b.params.len()
                && a.results.len() == b.results.len()
                // Parameters are CONTRAVARIANT: the subtype must accept everything the supertype
                // accepts, so the supertype's parameter must be a subtype of the subtype's.
                && b.params
                    .iter()
                    .zip(&a.params)
                    .all(|(&bp, &ap)| subtype_of(module, bp, ap))
                // Results are COVARIANT: the subtype may promise something more specific.
                && a.results
                    .iter()
                    .zip(&b.results)
                    .all(|(&ar, &br)| subtype_of(module, ar, br))
        }
        // A struct subtype may APPEND fields, never remove or reorder them: the prefix must match
        // so that any code holding the supertype reads the same fields at the same indices.
        (CompType::Struct(a), CompType::Struct(b)) => {
            a.len() >= b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(af, bf)| field_matches(module, af, bf))
        }
        (CompType::Array(a), CompType::Array(b)) => field_matches(module, a, b),
        // Different kinds never match — `(sub $an_array (struct))` is the case the suite tests.
        _ => false,
    }
}

/// Does field type `sub` match `sup`? Mutability must be **equal**, and it decides the variance:
/// an immutable field is covariant (read-only, so narrowing is safe), a mutable one is invariant
/// (it is also written through, so narrowing would let a write of the wider type land in it).
fn field_matches<T: TypeSpace + ?Sized>(
    module: &T,
    sub: &crate::module::FieldType,
    sup: &crate::module::FieldType,
) -> bool {
    use crate::module::StorageType;
    if sub.mutable != sup.mutable {
        return false;
    }
    match (sub.storage, sup.storage) {
        // A packed field matches only the identical packing: `i8` and `i16` are distinct storage,
        // and neither is a value type.
        (StorageType::I8, StorageType::I8) | (StorageType::I16, StorageType::I16) => true,
        (StorageType::Val(a), StorageType::Val(b)) => {
            if sup.mutable {
                // A mutable field is INVARIANT — written through as well as read — so the two must
                // be the same type. `==` is the same index-vs-structure approximation as
                // `decl_subtype_of` and errs the same way, accepting what it cannot separate.
                // Invariant: it must be the *same* type, decided canonically rather than by index —
                // two spellings of one type are one type, and `==` on the packed bits misses that.
                // Nullability is still part of the type, so it must match too: `(mut (ref $t))` and
                // `(mut (ref null $t))` are different fields.
                a == b
                    || (a.is_concrete()
                        && b.is_concrete()
                        && a.is_non_null_ref() == b.is_non_null_ref()
                        && module.types_equal(a.concrete_index(), b.concrete_index()))
            } else {
                subtype_of(module, a, b)
            }
        }
        _ => false,
    }
}

/// Every proposal a module names through its **declarations** — types, limits, segment
/// modes — as opposed to its instructions (gated in [`FuncValidator::step`]).
///
/// Declarations are checked separately from instructions on purpose: a disabled proposal
/// must not be reachable through a *type* while all its opcodes are refused. A module
/// could otherwise declare a `v128` global, or an `(array …)` type, with SIMD or GC off.
fn check_module_features(module: &Module, features: &Features) -> ValidateResult<()> {
    if *features == Features::all() {
        return Ok(()); // the default: nothing to gate, and no walk to pay for
    }

    // --- the type index space ---
    for (i, ct) in module.comp_types.iter().enumerate() {
        // A declared supertype is GC's `(sub …)` form.
        if module.supertypes.get(i).copied().flatten().is_some() {
            gate(Some(Feature::Gc), features)?;
        }
        match ct {
            CompType::Func(ft) => {
                if ft.results.len() > 1 {
                    gate(Some(Feature::MultiValue), features)?;
                }
                for &t in ft.params.iter().chain(&ft.results) {
                    gate_val_type(t, features)?;
                }
            }
            CompType::Struct(fields) => {
                gate(Some(Feature::Gc), features)?;
                for f in fields {
                    gate_val_type(f.storage.unpacked(), features)?;
                }
            }
            CompType::Array(f) => {
                gate(Some(Feature::Gc), features)?;
                gate_val_type(f.storage.unpacked(), features)?;
            }
        }
    }

    // --- memories: count, index width, sharing ---
    if module.memories.len() > 1 {
        gate(Some(Feature::MultiMemory), features)?;
    }
    for mt in &module.memories {
        if mt.limits.is64 {
            gate(Some(Feature::Memory64), features)?;
        }
        if mt.limits.shared {
            gate(Some(Feature::Threads), features)?;
        }
        if mt.page_size_log2.is_some() {
            gate(Some(Feature::CustomPageSizes), features)?;
        }
    }
    // A descriptor link on any type is custom-descriptors.
    if module.type_links.iter().any(|l| l.describes.is_some() || l.descriptor.is_some()) {
        gate(Some(Feature::CustomDescriptors), features)?;
    }
    // An EXACT function import is custom-descriptors (wasm-tools refuses kind `0x20` without it).
    if module.imports.iter().any(|i| i.exact) {
        gate(Some(Feature::CustomDescriptors), features)?;
    }

    // --- tables: a second table, or any element type other than `funcref` ---
    if module.tables.len() > 1 {
        gate(Some(Feature::ReferenceTypes), features)?;
    }
    for tt in &module.tables {
        if tt.element != V::FUNCREF { gate_val_type(tt.element, features)?; }
        // 🔒 A 64-bit TABLE is memory64's table64 half — wasm-tools: "memory64 must be enabled
        // for 64-bit tables".
        //
        // ⚠️⚠️ This gate existed for memories only, so `--features all,-memory64` accepted
        // `(table i64 1 funcref)`: the X3 shape again — a proposal gated at one of its two entry
        // points. A sweep of all 18 proposals against wasm-tools, each with the proposal
        // disabled, found this one and only this one (`scripts/feature-gate-sweep.ts`).
        if tt.limits.is64 {
            gate(Some(Feature::Memory64), features)?;
        }
        // A table initializer expression is function-references (`(table 1 funcref (ref.func $f))`).
        if tt.init.is_some() {
            gate(Some(Feature::FunctionReferences), features)?;
        }
    }

    // --- globals ---
    for g in &module.globals {
        gate_val_type(g.content, features)?;
    }

    // --- tags (EH). Imported tags are counted through `imports` below. ---
    if !module.tags.is_empty() {
        gate(Some(Feature::Exceptions), features)?;
    }
    for imp in &module.imports {
        if matches!(imp.ty, crate::module::Extern::Tag(_)) {
            gate(Some(Feature::Exceptions), features)?;
        }
    }

    // --- mutable globals: importing or exporting a `(mut …)` global is the mutable-globals proposal
    // (D2 `mutableGlobals`, the `wasm1` preset; contract v37). A module-internal mutable global is
    // WebAssembly 1.0 and is not gated. ---
    let crosses = |ty: &crate::module::Extern| matches!(ty, crate::module::Extern::Global(g) if g.mutable);
    if module.imports.iter().any(|i| crosses(&i.ty)) || module.exports.iter().any(|e| crosses(&e.ty)) {
        gate(Some(Feature::MutableGlobals), features)?;
    }

    // --- segments: a passive or declarative segment exists only to be named by a
    // bulk-memory instruction, so the mode itself is the proposal. ---
    for seg in &module.data {
        if !seg.active {
            gate(Some(Feature::BulkMemory), features)?;
        }
    }
    for elem in &module.elements {
        if elem.mode != crate::module::ElementMode::Active {
            gate(Some(Feature::BulkMemory), features)?;
        }
        // The const-expr element form (`(elem (ref func) (item …))`) is reference-types;
        // so is any element type other than plain `funcref`.
        if !elem.exprs.is_empty() {
            gate(Some(Feature::ReferenceTypes), features)?;
        }
        // 🔴 Only a type the module SPELLED is a proposal it uses. The function-index forms DERIVE
        // `(ref func)` (non-null, §5.5.12), and gating that derived type refused EVERY MVP element
        // segment with function-references off, so `--features mvp` refused ordinary compiled
        // programs (fib-rs, the Go fixtures …) that wasm-tools and wasmrt 0.9.0 accept. Found
        // 2026-10-23 by the H23 carry-forward over wasmtk's corpus, not by any spec file.
        if elem.explicit_type && elem.elem_type != V::FUNCREF {
            gate_val_type(elem.elem_type, features)?;
        }
    }

    Ok(())
}

/// Type-check a constant expression (§3.3.7 + extended-const `i32`/`i64` add/sub/mul). It
/// must produce exactly one value of `expected`. A `global.get x` may reference only a
/// *prior* immutable global. (v128.const and GC constant instructions land in v0.5.x.)
///
/// `at`: where the expression begins in the module. A refusal is noted where wasmtime reports it — at
/// the instruction refused, and for the value the expression leaves, at its `end` (W5) — in its words.
#[allow(clippy::too_many_arguments)]
fn validate_const_expr(
    module: &Module,
    expr: &[u8],
    expected: V,
    self_index: u32,
    refs: Option<&mut Vec<bool>>,
    features: &Features,
    funcs: &Funcs<'_>,
    at: Option<usize>,
) -> ValidateResult<()> {
    let mut op_at = 0;
    check_const_expr(module, expr, expected, self_index, refs, features, funcs, &mut op_at)
        .inspect_err(|_| mark(at.map(|a| a + op_at)))
}

/// wasmparser's visitor name for an instruction (`i32.add` → `visit_i32_add`), which its
/// constant-expression check prints; `None` where the two spellings are not known to agree.
fn visit_name(i: &Instr) -> Option<alloc::string::String> {
    if i.op == Op::SelectT {
        let one = matches!(&i.imm, Imm::SelectTypes(t) if t.len() == 1);
        return Some(if one { "visit_typed_select" } else { "visit_typed_select_multi" }.into());
    }
    let name = i.op.text_name();
    // a family tag has no name of its own; wasmparser splits ref.test / ref.cast / br_on_cast by nullability
    if name.is_empty() || name.starts_with("ref.test") || name.starts_with("ref.cast") || name.starts_with("br_on_cast") {
        return None;
    }
    Some(alloc::format!("visit_{}", name.replace('.', "_")))
}

/// The instruction at `op_at` in `expr` is not constant: wasmparser's words, naming it.
fn not_const(expr: &[u8], op_at: usize) -> ValidateError {
    if let Some(name) = expr.get(op_at..).and_then(opcode::first_instr).as_ref().and_then(visit_name) {
        say(|| alloc::format!("constant expression required: non-constant operator: {name}"));
    }
    ValidateError::ConstantExpressionRequired
}

/// Pop an operand that must be `want`, in wasmparser's words when it is missing or of another type.
fn pop_const_operand(stack: &mut Vec<V>, want: V) -> ValidateResult<()> {
    match stack.pop() {
        None => {
            say(|| alloc::format!("type mismatch: expected {} but nothing on stack", want.wat_name()));
            Err(ValidateError::TypeMismatch)
        }
        Some(got) if got != want => {
            say(|| alloc::format!("type mismatch: expected {}, found {}", want.wat_name(), got.wat_name()));
            Err(ValidateError::TypeMismatch)
        }
        Some(_) => Ok(()),
    }
}

/// [`validate_const_expr`]'s check; `op_at` is left at the instruction it stopped at.
#[allow(clippy::too_many_arguments)]
fn check_const_expr(
    module: &Module,
    expr: &[u8],
    expected: V,
    self_index: u32,
    mut refs: Option<&mut Vec<bool>>,
    features: &Features,
    funcs: &Funcs<'_>,
    op_at: &mut usize,
) -> ValidateResult<()> {
    let mut r = Reader::new(expr);
    let mut stack: Vec<V> = Vec::new();
    // The operand stack is bounded by the expression's own LENGTH: every value on it was pushed
    // by an instruction, and no instruction is shorter than one byte.
    //
    // ⚠️⚠️ This was a flat `8`, which is not a rule about constant expressions — it is a guess.
    // `(global (ref $s) (struct.new $s …))` on a struct with **nine** fields, `array.new_fixed`
    // with nine elements, and an extended-const chain nine deep are all valid, all refused, and
    // all reported as `ConstantExpressionRequired` — a wrong REASON as well as a wrong verdict
    // (wasm-tools and wasmtime 48 accept every one). A differential fuzz against `wasm-tools
    // smith` reproduced it on its own within 25 modules. The bound still exists, because a
    // hostile initializer must not be able to ask for unbounded memory — it is just derived from
    // the input instead of picked, so it cannot refuse anything a valid expression can express.
    let ceiling = expr.len();
    let push = |stack: &mut Vec<V>, t: V| -> ValidateResult<()> {
        if stack.len() >= ceiling {
            return Err(ValidateError::ConstantExpressionRequired);
        }
        stack.push(t);
        Ok(())
    };
    loop {
        *op_at = r.pos();
        match r.read_byte()? {
            0x0b => break, // end
            0x41 => {
                r.read_var_i32()?;
                push(&mut stack, V::I32)?;
            }
            0x42 => {
                r.read_var_i64()?;
                push(&mut stack, V::I64)?;
            }
            0x43 => {
                r.read_bytes(4)?;
                push(&mut stack, V::F32)?;
            }
            0x44 => {
                r.read_bytes(8)?;
                push(&mut stack, V::F64)?;
            }
            0x23 => {
                // global.get x — only a prior, immutable global.
                let gi = r.read_var_u32()?;
                if gi >= self_index {
                    say(|| alloc::format!("unknown global {gi}: global index out of bounds"));
                    return Err(ValidateError::UndefinedGlobal);
                }
                if module.globals[gi as usize].mutable {
                    say(|| "constant expression required: global.get of mutable global".into());
                    return Err(ValidateError::ConstantExpressionRequired);
                }
                push(&mut stack, module.globals[gi as usize].content)?;
            }
            0xd0 => {
                // ref.null <heaptype>
                gate(Some(Feature::ReferenceTypes), features)?;
                let heap =
                    opcode::read_heap_type(&mut r).map_err(|_| ValidateError::ConstantExpressionRequired)?;
                let vt = ref_type_val_type(
                    module,
                    RefType {
                        nullable: true,
                        heap,
                    },
                )
                .inspect_err(|_| {
                    if let HeapType::Concrete(i) | HeapType::Exact(i) = heap {
                        say(|| alloc::format!("unknown type {i}: type index out of bounds"));
                    }
                })?;
                gate_val_type(vt, features)?;
                push(&mut stack, vt)?;
            }
            0xd2 => {
                // ref.func x
                gate(Some(Feature::ReferenceTypes), features)?;
                let fi = r.read_var_u32()?;
                if funcs.sig(fi).is_none() {
                    say(|| alloc::format!("unknown function {fi}: function index out of bounds"));
                    return Err(ValidateError::UndefinedFunc);
                }
                if let Some(set) = refs.as_deref_mut()
                    && (fi as usize) < set.len() {
                        set[fi as usize] = true; // ref.func outside a body DECLARES it (C.refs)
                    }
                // Exact for a DEFINED function, inexact for an import — the body rule's twin (see
                // `Op::RefFunc`); a constant expression is a second copy of the same typing.
                if let (Some(ti), exact) = funcs.decl(fi) {
                    let t = if exact {
                        V::exact_ref(false, RefHeap::Func, ti)
                    } else {
                        V::concrete_ref(false, RefHeap::Func, ti)
                    };
                    push(&mut stack, t)?;
                } else {
                    push(&mut stack, V::FUNCREF_NN)?;
                }
            }
            // The GC constant forms (§3.3.11). Typed here exactly as their instruction
            // counterparts are in the body validator — the *same* six the interpreter evaluates, so
            // the two cannot disagree about what a constant expression is. They were rejected by
            // both, which was consistent but stopped whole modules building: a rejected global
            // initializer takes every later assertion in the file with it.
            0xfb => {
                gate(Some(Feature::Gc), features)?;
                let sub = r.read_var_u32()?;
                match sub {
                    // struct.new t / struct.new_default t
                    // struct.new_desc / struct.new_default_desc — constant (a global may build a whole
                    // descriptor chain). Same typing as the body forms.
                    0x20 | 0x21 => {
                        let ti = r.read_var_u32()?;
                        let d = descriptor_of(module, ti)?;
                        let got = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                        if !subtype_of(module, got, V::exact_ref(true, RefHeap::Struct, d)) {
                            return Err(ValidateError::TypeMismatch);
                        }
                        let fields = module
                            .struct_fields(ti)
                            .ok_or(ValidateError::UndefinedType)?
                            .to_vec();
                        if sub == 0x20 {
                            for f in fields.iter().rev() {
                                let got = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                                if !subtype_of(module, got, f.storage.unpacked()) {
                                    return Err(ValidateError::TypeMismatch);
                                }
                            }
                        } else if fields.iter().any(|f| f.storage.unpacked().is_non_null_ref()) {
                            return Err(ValidateError::TypeMismatch);
                        }
                        push(&mut stack, V::exact_ref(false, RefHeap::Struct, ti))?;
                    }
                    0x00 | 0x01 => {
                        let ti = r.read_var_u32()?;
                        check_plainly_allocatable(module, ti)?;
                        let fields = module
                            .struct_fields(ti)
                            .ok_or(ValidateError::UndefinedType)?
                            .to_vec();
                        if sub == 0x00 {
                            // Fields are popped in declaration order, so check them in reverse.
                            for f in fields.iter().rev() {
                                let got = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                                if !subtype_of(module, got, f.storage.unpacked()) {
                                    return Err(ValidateError::TypeMismatch);
                                }
                            }
                        }
                        push(&mut stack, V::exact_ref(false, RefHeap::Struct, ti))?;
                    }
                    // array.new t (init, len) / array.new_default t (len)
                    0x06 | 0x07 => {
                        let ti = r.read_var_u32()?;
                        let f = module
                            .array_field(ti)
                            .ok_or(ValidateError::UndefinedType)?;
                        let len = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                        if len != V::I32 {
                            return Err(ValidateError::TypeMismatch);
                        }
                        if sub == 0x06 {
                            let init = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                            if !subtype_of(module, init, f.storage.unpacked()) {
                                return Err(ValidateError::TypeMismatch);
                            }
                        }
                        push(&mut stack, V::exact_ref(false, RefHeap::Array, ti))?;
                    }
                    // array.new_fixed t n
                    0x08 => {
                        let ti = r.read_var_u32()?;
                        let n = r.read_var_u32()?;
                        let f = module
                            .array_field(ti)
                            .ok_or(ValidateError::UndefinedType)?;
                        for _ in 0..n {
                            let got = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                            if !subtype_of(module, got, f.storage.unpacked()) {
                                return Err(ValidateError::TypeMismatch);
                            }
                        }
                        push(&mut stack, V::exact_ref(false, RefHeap::Array, ti))?;
                    }
                    // any.convert_extern / extern.convert_any. Constant per §3.3.11, and
                    // `extern.wast`'s very first global is `(extern.convert_any (ref.null any))`
                    // — without these the whole module fails to build and takes every later
                    // assertion in the file with it.
                    0x1a | 0x1b => {
                        let got = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                        let (want, from, to) = if sub == 0x1a {
                            (V::EXTERNREF, V::ANYREF, V::ANYREF_NN)
                        } else {
                            (V::ANYREF, V::EXTERNREF, V::EXTERNREF_NN)
                        };
                        if !subtype_of(module, got, want) {
                            return Err(ValidateError::TypeMismatch);
                        }
                        push(&mut stack, if got.is_non_null_ref() { to } else { from })?;
                    }
                    // ref.i31
                    0x1c => {
                        let got = stack.pop().ok_or(ValidateError::StackUnderflow)?;
                        if got != V::I32 {
                            return Err(ValidateError::TypeMismatch);
                        }
                        push(&mut stack, V::I31REF_NN)?;
                    }
                    // Everything else in the 0xFB family is not constant. Refused, not assumed.
                    _ => return Err(not_const(expr, *op_at)),
                }
            }
            // i32 / i64 add, sub, mul (extended-const): the second operand is popped first, as wasmparser
            // does, so the operand it names is the one it names
            op @ (0x6a..=0x6c | 0x7c..=0x7e) => {
                gate(Some(Feature::ExtendedConst), features)?;
                let t = if op <= 0x6c { V::I32 } else { V::I64 };
                pop_const_operand(&mut stack, t)?;
                pop_const_operand(&mut stack, t)?;
                push(&mut stack, t)?;
            }
            // `v128.const` — the SIMD prefix. The interpreter has evaluated this in a
            // const-expr since v0.6.5, so rejecting it here was a **false rejection**: a
            // module with a `v128` global validated as invalid despite running correctly.
            // Nothing but `v128.const` is constant in the 0xfd family.
            0xfd => {
                gate(Some(Feature::Simd), features)?;
                if r.read_var_u32()? != 0x0c {
                    return Err(not_const(expr, *op_at));
                }
                r.read_bytes(16)?;
                push(&mut stack, V::V128)?;
            }
            // The GC constant instructions (`struct.new`, `array.new*`, `ref.i31`, 0xfb …)
            // stay rejected, and the interpreter's `eval_const_expr` rejects them too — so
            // validator and engine agree. That is a missing feature, tracked in
            // `cmem/known-issues.md`, not a disagreement.
            _ => return Err(not_const(expr, *op_at)),
        }
    }
    // At the `end`, in wasmparser's order: the value the expression must leave, then nothing else.
    match stack.last() {
        None => {
            say(|| alloc::format!("type mismatch: expected {} but nothing on stack", expected.wat_name()));
            Err(ValidateError::TypeMismatch)
        }
        Some(&got) if !subtype_of(module, got, expected) => {
            say(|| alloc::format!("type mismatch: expected {}, found {}", expected.wat_name(), got.wat_name()));
            Err(ValidateError::TypeMismatch)
        }
        Some(_) if stack.len() > 1 => {
            say(|| "type mismatch: values remaining on stack at end of block".into());
            Err(ValidateError::TypeMismatch)
        }
        Some(_) => Ok(()),
    }
}

fn validate_function(
    module: &Module,
    ft: &FuncType,
    code: &Code,
    refs: Option<&[bool]>,
    funcs: &Funcs<'_>,
    features: &Features,
) -> ValidateResult<()> {
    let locals = expand_locals(ft, &code.locals, features)?;

    // A malformed instruction stream was refused at decode time, where it belongs (`module::decode`
    // reads every body). The module keeps the bytes only (4.0.0, W5 item 9), so they are decoded
    // again here; a failure is only possible for a hand-built `Code`.
    let instrs = code.decode_ir().map_err(ValidateError::Decode)?;

    let mut v = FuncValidator::begin(module, features, refs, funcs, ft, &locals, code.body_offset)?;
    for instr in &instrs {
        // On failure, stamp the absolute module offset of the instruction that failed:
        // `Instr::offset` is body-relative (added at T9a#7) and `Code::body_offset` is the body's
        // own position, so their sum is the number wasmtime prints as "at offset N".
        v.step(instr).inspect_err(|_| {
            note_offset(code.body_offset.saturating_add(instr.offset));
        })?;
    }
    if !v.ctrls.is_empty() {
        return Err(ValidateError::ControlUnderflow); // missing `end`
    }
    Ok(())
}

/// A function's locals: its parameters, then its declared locals expanded from their run-length form.
/// Summed first (checked against the cap), then expanded, so a huge run cannot allocate first.
fn expand_locals(ft: &FuncType, decl: &[crate::module::Local], features: &Features) -> ValidateResult<Vec<V>> {
    let mut declared: u64 = 0;
    for l in decl {
        declared += u64::from(l.count);
    }
    if declared + ft.params.len() as u64 > MAX_LOCALS {
        return Err(ValidateError::TooManyLocals);
    }
    let mut locals: Vec<V> = Vec::with_capacity(ft.params.len() + declared as usize);
    locals.extend_from_slice(&ft.params);
    for l in decl {
        // A declared local is a value-type position like any other: `(local v128)` needs
        // SIMD even if the body never touches a vector instruction.
        gate_val_type(l.ty, features)?;
        locals.resize(locals.len() + l.count as usize, l.ty);
    }
    Ok(locals)
}

/// A function body's first error on the merged path ([`crate::module::decode_validated`]): whichever
/// wasmtime meets first while reading it — a malformed instruction, or an ill-typed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BodyError {
    Decode(crate::types::DecodeError),
    Invalid(ValidateError),
}

/// Decode AND validate one function body in a single pass, an instruction at a time — each checked as
/// soon as it is read, as wasmtime does (owner, 2026-11-24: "merge the decoding with validation"). So in
/// a body that is ill-typed early and malformed later the type error is reported, where reading the
/// whole body first reported the malformed byte. `body` starts at module offset `origin`. Without a
/// data-count section, an instruction that names a data segment is refused where it stands.
#[allow(clippy::too_many_arguments)]
pub(crate) fn decode_and_validate_body(
    module: &Module,
    ft: &FuncType,
    decl: &[crate::module::Local],
    body: &[u8],
    origin: u32,
    refs: &[bool],
    funcs: &Funcs<'_>,
    features: &Features,
    has_data_count: bool,
) -> Result<Vec<Instr>, BodyError> {
    let locals = expand_locals(ft, decl, features).map_err(BodyError::Invalid)?;
    let mut v = FuncValidator::begin(module, features, Some(refs), funcs, ft, &locals, origin).map_err(BodyError::Invalid)?;
    v.no_data_count = !has_data_count;
    let mut failed: Option<BodyError> = None;
    let decoded = crate::opcode::decode_body_checked(body, origin as usize, &mut |instr: &Instr| {
        match v.step(instr) {
            Ok(()) => true,
            // "data count section required" stays a decode-stage refusal (as `decode` reports it), at the instruction
            Err(ValidateError::Decode(DecodeError::DataCountRequired)) => {
                crate::reader::note_decode_at(origin as usize + instr.offset as usize);
                failed = Some(BodyError::Decode(DecodeError::DataCountRequired));
                false
            }
            Err(e) => {
                note_offset(origin.saturating_add(instr.offset));
                failed = Some(BodyError::Invalid(e));
                false
            }
        }
    });
    if let Some(f) = failed {
        return Err(f);
    }
    let ir = decoded.map_err(BodyError::Decode)?;
    if !v.ctrls.is_empty() {
        return Err(BodyError::Invalid(ValidateError::ControlUnderflow)); // missing `end`
    }
    Ok(ir)
}

/// wasmparser 0.263's words for an error raised inside a function body, where its raise site noted none:
/// the ones whose sentence is fixed, and the ones that name the index the instruction itself carries
/// (`call 7` → "unknown function 7: function index out of bounds"). `say` keeps a site's own words.
fn default_words(e: &ValidateError, instr: &Instr) {
    let idx = match &instr.imm {
        Imm::Func(i) | Imm::Tag(i) | Imm::Data(i) | Imm::Elem(i) | Imm::Local(i) => Some(*i),
        Imm::MemInit { data, .. } => Some(*data),
        Imm::TableInit { elem, .. } => Some(*elem),
        Imm::GcTypeSeg { seg, .. } => Some(*seg),
        _ => None,
    };
    // A heap type names its type index in wasmparser's words ("unknown type 7: …", its `check_heap_type`).
    // So does a VALUE type naming one — a block's, `if`'s or `try_table`'s result `(ref $t)`, a typed
    // `select`'s — which said "index outside the decoded space" until 2026-12-04 (wasm-tools 1.263 measured).
    let value_heap = |bt: &opcode::BlockType| match *bt {
        opcode::BlockType::ConcreteRef { type_index, .. } => Some(HeapType::Concrete(type_index)),
        opcode::BlockType::ExactRef { type_index, .. } => Some(HeapType::Exact(type_index)),
        _ => None,
    };
    let heap = match &instr.imm {
        Imm::RefType(h) | Imm::RefCast(RefType { heap: h, .. }) => Some(*h),
        Imm::BlockType(bt) => value_heap(bt),
        Imm::TryTable(tt) => value_heap(&tt.block_type),
        Imm::SelectTypes(tys) => tys.iter().find_map(value_heap),
        _ => None,
    };
    if let (ValidateError::UndefinedType | ValidateError::Decode(DecodeError::IndexOutOfRange), Some(HeapType::Concrete(i) | HeapType::Exact(i))) = (e, heap) {
        say(|| alloc::format!("unknown type {i}: type index out of bounds"));
        return;
    }
    match (e, idx) {
        // call_ref's type is checked as a heap type, which names it (wasmparser's `check_call_ref_ty`; W5)
        (ValidateError::UndefinedType, Some(i)) if matches!(instr.op, Op::CallRef | Op::ReturnCallRef) => {
            say(|| alloc::format!("unknown type {i}: type index out of bounds"));
        }
        (ValidateError::UndefinedFunc, Some(i)) => say(|| alloc::format!("unknown function {i}: function index out of bounds")),
        (ValidateError::UndefinedTag, Some(i)) => say(|| alloc::format!("unknown tag {i}: tag index out of bounds")),
        (ValidateError::UndefinedData, Some(i)) => say(|| alloc::format!("unknown data segment {i}")),
        (ValidateError::UndefinedElem, Some(i)) => say(|| alloc::format!("unknown elem segment {i}: segment index out of bounds")),
        (ValidateError::UninitializedLocal, Some(i)) => say(|| alloc::format!("uninitialized local: {i}")),
        (ValidateError::UndefinedGlobal, _) => say(|| "unknown global: global index out of bounds".into()),
        (ValidateError::UndefinedType, _) => say(|| "unknown type: type index out of bounds".into()),
        (ValidateError::UndeclaredFuncRef, _) => say(|| "undeclared function reference".into()),
        (ValidateError::ImmutableField, _) if instr.op == Op::StructSet => {
            say(|| "invalid struct modification: struct field is immutable".into());
        }
        (ValidateError::ImmutableField, _) => say(|| "invalid array modification: array is immutable".into()),
        (ValidateError::ImmutableGlobal, _) => say(|| "global is immutable: cannot modify it with `global.set`".into()),
        (ValidateError::InvalidAlignment, _) if matches!(instr.imm, Imm::Atomic(_)) => {
            say(|| "atomic instructions must always specify maximum alignment".into());
        }
        (ValidateError::InvalidAlignment, _) => {
            say(|| "invalid memop alignment: alignment must not be larger than natural".into());
        }
        _ => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StackType {
    Val(V),
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    Block,
    Loop,
    If,
    Else,
    /// A `try_table` (EH, exnref encoding) — block-shaped; its catch clauses are checked
    /// when the frame is pushed.
    TryTable,
    /// A legacy `try` — block-shaped until a `catch`/`catch_all` closes its body section.
    TryLegacy,
    /// A legacy `catch`/`catch_all` handler section.
    CatchLegacy,
}

struct Frame {
    kind: FrameKind,
    start: Vec<V>,
    end: Vec<V>,
    height: usize,
    is_unreachable: bool,
    init_snapshot: Vec<bool>,
}

struct FuncValidator<'a> {
    module: &'a Module,
    /// The proposals this engine accepts. Consulted once per instruction in
    /// [`FuncValidator::step`] via the `op_feature` table, so no arm can forget its gate.
    features: &'a Features,
    refs: Option<&'a [bool]>,
    /// Each function's type, by index ([`Funcs`]).
    funcs: &'a Funcs<'a>,
    locals: &'a [V],
    results: &'a [V],
    local_init: Vec<bool>,
    vals: Vec<StackType>,
    ctrls: Vec<Frame>,
    /// The module has no data-count section, and this is the one-pass path, which has not judged that yet
    /// (`decode` judges it after reading every body): an instruction naming a data segment is refused at
    /// the point wasmparser refuses it — after the proposal gate and the memory index (review B2).
    no_data_count: bool,
    /// The body's offset from the start of the module, so a refusal about ONE immediate byte can
    /// report that byte (`Instr::imm_at`, `CallIndirect::table_at`), as wasmtime does.
    body_offset: u32,
}

impl<'a> FuncValidator<'a> {
    /// A validator for one body, its implicit outer block already open. Local-init: params and
    /// defaultable locals start initialized; a non-nullable-ref local starts uninitialized
    /// (function-references, §3.3.5).
    #[allow(clippy::too_many_arguments)]
    fn begin(
        module: &'a Module,
        features: &'a Features,
        refs: Option<&'a [bool]>,
        funcs: &'a Funcs<'a>,
        ft: &'a FuncType,
        locals: &'a [V],
        body_offset: u32,
    ) -> ValidateResult<Self> {
        let n_params = ft.params.len();
        let local_init: Vec<bool> = locals
            .iter()
            .enumerate()
            .map(|(i, t)| i < n_params || !t.is_non_null_ref())
            .collect();
        let mut v = FuncValidator {
            module,
            features,
            refs,
            funcs,
            locals,
            results: &ft.results,
            local_init,
            vals: Vec::new(),
            ctrls: Vec::new(),
            body_offset,
            no_data_count: false,
        };
        // The whole body is an implicit block of type [] -> results.
        v.push_ctrl(FrameKind::Block, Vec::new(), ft.results.clone())?;
        Ok(v)
    }

    fn push_val_t(&mut self, t: V) {
        self.vals.push(StackType::Val(t));
    }
    fn push_val(&mut self, st: StackType) {
        self.vals.push(st);
    }
    fn push_vals(&mut self, ts: &[V]) {
        for &t in ts {
            self.push_val_t(t);
        }
    }

    fn pop_val(&mut self) -> ValidateResult<StackType> {
        self.pop_val_for(None)
    }
    /// Pop one operand, `expect`ed to be of a type (for the words of an empty stack).
    fn pop_val_for(&mut self, expect: Option<V>) -> ValidateResult<StackType> {
        let top = self.ctrls.last().ok_or(ValidateError::ControlUnderflow)?;
        if self.vals.len() == top.height {
            if top.is_unreachable {
                return Ok(StackType::Unknown);
            }
            say(|| {
                let desc = expect.map_or("a type", V::wat_name);
                alloc::format!("type mismatch: expected {desc} but nothing on stack")
            });
            return Err(ValidateError::StackUnderflow);
        }
        Ok(self.vals.pop().unwrap())
    }
    fn pop_expect(&mut self, expect: V) -> ValidateResult<StackType> {
        let actual = self.pop_val_for(Some(expect))?;
        if let StackType::Val(t) = actual
            && !subtype_of(self.module, t, expect) {
                // The one place that knows BOTH types, which is what makes "expected i32, found
                // i64" possible at all — wasmtime's wording, captured here rather than
                // reconstructed by a caller that no longer has the operand.
                note_types(expect, t);
                say(|| alloc::format!("type mismatch: expected {}, found {}", expect.wat_name(), t.wat_name()));
                return Err(ValidateError::TypeMismatch);
            }
        Ok(actual)
    }
    fn pop_vals(&mut self, ts: &[V]) -> ValidateResult<()> {
        let mut i = ts.len();
        while i > 0 {
            i -= 1;
            self.pop_expect(ts[i])?;
        }
        Ok(())
    }
    fn pop_ref(&mut self) -> ValidateResult<StackType> {
        let st = self.pop_val()?;
        if let StackType::Val(v) = st
            && !v.is_ref() {
                say(|| alloc::format!("type mismatch: expected ref but found {}", v.wat_name()));
                return Err(ValidateError::TypeMismatch);
            }
        Ok(st)
    }

    /// wasmparser's `check_data_segment`: a data-count section is required, then the index must be in range.
    fn check_data_segment(&self, index: u32) -> ValidateResult<()> {
        if self.no_data_count {
            return Err(ValidateError::Decode(DecodeError::DataCountRequired));
        }
        if index as usize >= self.module.data.len() {
            say(|| alloc::format!("unknown data segment {index}"));
            return Err(ValidateError::UndefinedData);
        }
        Ok(())
    }

    fn require_memory(&self, index: u32) -> ValidateResult<()> {
        if index as usize >= self.module.memories.len() {
            say(|| alloc::format!("unknown memory {index}"));
            return Err(ValidateError::MissingMemory);
        }
        Ok(())
    }
    /// A table’s INDEX type: `i64` on a 64-bit table (table64), `i32` otherwise.
    ///
    /// The exact analogue of [`Self::mem_addr_ty`]. ⚠️ Every table instruction’s index, length and
    /// count operand is this type — hardcoding `i32` is what made every `table_*64.wast` file
    /// unrunnable, and it is why `table.copy` between a 32- and a 64-bit table types its
    /// operands from the DESTINATION and SOURCE separately rather than assuming they agree.
    fn table_addr_ty(&self, index: u32) -> V {
        if self
            .module
            .tables
            .get(index as usize)
            .is_some_and(|t| t.limits.is64)
        {
            V::I64
        } else {
            V::I32
        }
    }
    fn mem_addr_ty(&self, index: u32) -> V {
        if self.module.memories[index as usize].limits.is64 {
            V::I64
        } else {
            V::I32
        }
    }
    fn check_mem_offset(&self, index: u32, offset: u64) -> ValidateResult<()> {
        if !self.module.memories[index as usize].limits.is64 && offset > u64::from(u32::MAX) {
            return Err(ValidateError::InvalidMemArgOffset);
        }
        Ok(())
    }

    fn push_ctrl(&mut self, kind: FrameKind, start: Vec<V>, end: Vec<V>) -> ValidateResult<()> {
        if self.ctrls.len() >= MAX_CTRL_DEPTH {
            return Err(ValidateError::NestingTooDeep);
        }
        let height = self.vals.len();
        let init_snapshot = self.local_init.clone();
        self.push_vals(&start);
        self.ctrls.push(Frame {
            kind,
            start,
            end,
            height,
            is_unreachable: false,
            init_snapshot,
        });
        Ok(())
    }
    fn pop_ctrl(&mut self) -> ValidateResult<Frame> {
        let end = self
            .ctrls
            .last()
            .ok_or(ValidateError::ControlUnderflow)?
            .end
            .clone();
        self.pop_vals(&end)?;
        let frame = self.ctrls.pop().ok_or(ValidateError::ControlUnderflow)?;
        if self.vals.len() != frame.height {
            say(|| "type mismatch: values remaining on stack at end of block".into());
            return Err(ValidateError::StackHeightMismatch);
        }
        Ok(frame)
    }
    fn set_unreachable(&mut self) {
        let top = self.ctrls.last_mut().unwrap();
        self.vals.truncate(top.height);
        top.is_unreachable = true;
    }

    fn label_types_at(&self, n: u32) -> ValidateResult<Vec<V>> {
        if n as usize >= self.ctrls.len() {
            say(|| "unknown label: branch depth too large".into());
            return Err(ValidateError::UnknownLabel);
        }
        let frame = &self.ctrls[self.ctrls.len() - 1 - n as usize];
        Ok(if frame.kind == FrameKind::Loop {
            frame.start.clone()
        } else {
            frame.end.clone()
        })
    }

    fn local_at(&self, i: u32) -> ValidateResult<V> {
        self.locals.get(i as usize).copied().ok_or_else(|| {
            say(|| alloc::format!("unknown local {i}: local index out of bounds"));
            ValidateError::UndefinedLocal
        })
    }
    /// §3.3.8: a tail call's callee results must satisfy the **enclosing function's** declared
    /// results — the callee returns to *our* caller, so our signature fixes the type.
    ///
    /// ⚠️ **This is SUBTYPING, not equality**, and getting that wrong is the same mistake this
    /// project has now made at four sites: `return_call_ref` shipped with an equality check and so
    /// refused valid modules — `(func (result (ref null $t)))` tail-calling a callee that returns
    /// `(ref $t)` is legal, because a non-nullable reference is a subtype of the nullable one.
    /// Equality is wrong in the *refusing* direction here, which is why nothing caught it: a
    /// rejected valid module is a failing conformance assertion, never a wrong answer.
    ///
    /// One authority for all three tail forms. They had three copies of the check, which by this
    /// project's own history means three copies of whatever is wrong with it.
    fn check_tail_results(&self, callee: &[V]) -> ValidateResult<()> {
        if callee.len() != self.results.len()
            || !callee
                .iter()
                .zip(self.results.iter())
                .all(|(&got, &want)| subtype_of(self.module, got, want))
        {
            return Err(ValidateError::TypeMismatch);
        }
        Ok(())
    }
    fn table_elem_type(&self, i: u32) -> ValidateResult<V> {
        self.module.tables.get(i as usize).map(|t| t.element).ok_or_else(|| {
            say(|| alloc::format!("unknown table {i}: table index out of bounds"));
            ValidateError::UndefinedTable
        })
    }

    /// (pop, push) types of a block signature (§5.3.6).
    /// Look up a struct's field, bounds-checking the field index.
    fn struct_field(&self, ti: u32, fi: u32) -> ValidateResult<crate::module::FieldType> {
        let fields = self
            .module
            .struct_fields(ti)
            .ok_or(ValidateError::UndefinedType)?;
        fields
            .get(fi as usize)
            .copied()
            .ok_or(ValidateError::UndefinedField)
    }

    /// Every `want[i]` must be a subtype of `got[i]` (same length) — used to check that a
    /// catch handler's pushed values fit its target label.
    fn match_types(&self, want: &[V], got: &[V]) -> ValidateResult<()> {
        if want.len() != got.len() {
            return Err(ValidateError::TypeMismatch);
        }
        for (&w, &g) in want.iter().zip(got) {
            if !subtype_of(self.module, w, g) {
                return Err(ValidateError::TypeMismatch);
            }
        }
        Ok(())
    }

    /// A `try_table` catch clause branches to `lt` (its target label's types) carrying the
    /// tag's params (`catch`/`catch_ref`), plus an `exnref` for the `_ref` variants, and
    /// nothing at all for `catch_all`. Check those against `lt`.
    fn check_catch(&self, c: &opcode::Catch, lt: &[V]) -> ValidateResult<()> {
        match c.kind {
            opcode::CatchKind::Catch => {
                let ft = self
                    .module
                    .tag_type(c.tag)
                    .ok_or(ValidateError::UndefinedTag)?;
                self.match_types(&ft.params, lt)
            }
            opcode::CatchKind::CatchRef => {
                let ft = self
                    .module
                    .tag_type(c.tag)
                    .ok_or(ValidateError::UndefinedTag)?;
                if lt.len() != ft.params.len() + 1 {
                    return Err(ValidateError::TypeMismatch);
                }
                self.match_types(&ft.params, &lt[..ft.params.len()])?;
                // ⚠️ The handler pushes a **non-null** `(ref exn)` — an exception always exists —
                // so the label must ACCEPT one. Asking `exnref <: lt.last()` demanded a nullable
                // label and refused `(result … (ref exn))`, which is the spelling `try_table.wast`
                // uses for `catch_ref1`; `catch_ref2` writes `(ref null exn)` and both are valid,
                // so the relation has to run this way round.
                if !subtype_of(self.module, V::EXNREF_NN, lt[lt.len() - 1]) {
                    return Err(ValidateError::TypeMismatch);
                }
                Ok(())
            }
            opcode::CatchKind::CatchAll => {
                if lt.is_empty() {
                    Ok(())
                } else {
                    Err(ValidateError::TypeMismatch)
                }
            }
            opcode::CatchKind::CatchAllRef => {
                if lt.len() == 1 && subtype_of(self.module, V::EXNREF_NN, lt[0]) {
                    Ok(())
                } else {
                    Err(ValidateError::TypeMismatch)
                }
            }
        }
    }

    /// Resolve a decoded VALUE type — a block result or a typed `select` result — to a `ValType`,
    /// and gate it. The one place both go through, so a `select` result is exactly as legal as the
    /// same type as a block result.
    fn resolve_value_type(&self, bt: opcode::BlockType) -> ValidateResult<V> {
        let t = match bt {
            opcode::BlockType::Value(t) => t,
            opcode::BlockType::ConcreteRef { nullable, type_index } => ref_type_val_type(
                self.module,
                RefType { nullable, heap: HeapType::Concrete(type_index) },
            )?,
            opcode::BlockType::ExactRef { nullable, type_index } => ref_type_val_type(
                self.module,
                RefType { nullable, heap: HeapType::Exact(type_index) },
            )?,
            // Not a value type; the decoder never produces these where a value type is read.
            opcode::BlockType::Empty | opcode::BlockType::TypeIndex(_) => {
                return Err(ValidateError::TypeMismatch);
            }
        };
        gate_val_type(t, self.features)?;
        Ok(t)
    }

    fn block_sig(&self, bt: opcode::BlockType) -> ValidateResult<(Vec<V>, Vec<V>)> {
        match bt {
            opcode::BlockType::Empty => Ok((Vec::new(), Vec::new())),
            opcode::BlockType::TypeIndex(i) => {
                let ft = self.module.func_sig(i).ok_or(ValidateError::UndefinedType)?;
                // A block signature that takes parameters, or returns more than one value,
                // is exactly what multi-value added — the single-valtype spelling above
                // covers everything WebAssembly 1.0 can express. (The referenced type's
                // own value types are gated with the type section.)
                if !ft.params.is_empty() || ft.results.len() > 1 {
                    gate(Some(Feature::MultiValue), self.features)?;
                }
                Ok((ft.params, ft.results))
            }
            // A single value type — including `(ref null? $t)`, which the decoder leaves unresolved
            // because only the module's type section says which family `$t` belongs to.
            vt => Ok((Vec::new(), vec![self.resolve_value_type(vt)?])),
        }
    }

    /// Validate one instruction. A failure that noted no words of its own gets wasmparser's for its
    /// kind, from the instruction's own immediates (see [`default_words`]).
    fn step(&mut self, instr: &Instr) -> ValidateResult<()> {
        self.step_inner(instr).inspect_err(|e| default_words(e, instr))
    }

    fn step_inner(&mut self, instr: &Instr) -> ValidateResult<()> {
        if self.ctrls.is_empty() {
            return Err(ValidateError::ControlUnderflow); // code after the final `end`
        }
        // The proposal gate, applied once for every instruction from the one `op_feature`
        // table — so an arm below cannot be added without inheriting its gate. The `0xFD`
        // family needs the sub-opcode to tell plain SIMD from relaxed SIMD, so it refines
        // the family-level answer.
        if self.features != &Features::all() {
            gate(op_feature(instr.op), self.features)?;
            if let Imm::Simd(s) = &instr.imm {
                gate(Some(simd_sub_feature(s.sub)), self.features)?;
            }
            // WebAssembly 1.0 writes `call_indirect`'s table operand as ONE zero byte; reference-types
            // made it a LEB table index, so an overlong encoding (`80 00`) is that proposal (wasm-tools'
            // `call-indirect-overlong`, a reference-types name; contract v37's matrix). wasmrt accepted
            // it under every feature set until 2026-10-24.
            // 🆕 3.0.0 (review I1 and its siblings): the bytes a disabled proposal leaves with ONE
            // legal value are refused AT that byte, in wasmtime's words — wasmtime 51 and
            // wasm-tools 1.263 measured 2026-11-23 on `1_fib-rs.wasm` ("zero byte expected (at
            // offset 0x25c)", 604) and on hand-built modules. Until then `call_indirect` reported
            // the instruction (598) as a disabled proposal, `memory.size`/`memory.grow` reported
            // `MissingMemory` at the instruction or ACCEPTED an overlong `80 00`, and a memarg with
            // the memory-index flag was accepted outright.
            // Only `call_indirect`: `return_call_indirect` (tail-call) reads its table index as a plain
            // LEB, so wasm-tools accepts an overlong one there — wasmrt refused it until 2026-11-23.
            if !self.features.reference_types && instr.op == Op::CallIndirect
                && let Imm::CallIndirect(ci) = &instr.imm
                    && (ci.overlong || ci.table != 0) {
                        note_offset(self.body_offset.saturating_add(ci.table_at));
                        return Err(ValidateError::ZeroByteExpected);
                    }
            if !self.features.multi_memory {
                let at = self.body_offset.saturating_add(instr.imm_at());
                match &instr.imm {
                    Imm::MemIndex(m)
                        if matches!(instr.op, Op::MemorySize | Op::MemoryGrow)
                            && (*m != 0 || instr.imm_len != 1) =>
                    {
                        note_offset(at);
                        return Err(ValidateError::ZeroByteExpected);
                    }
                    Imm::Mem(MemArg { memory_flag: true, .. }) => {
                        note_offset(at);
                        return Err(ValidateError::MemopReservedFlags);
                    }
                    Imm::Simd(s) if s.mem.memory_flag => {
                        note_offset(at);
                        return Err(ValidateError::MemopReservedFlags);
                    }
                    Imm::Atomic(a) if a.mem.memory_flag => {
                        note_offset(at);
                        return Err(ValidateError::MemopReservedFlags);
                    }
                    _ => {}
                }
            }
            // A typed `select` names its result type outright, so `(select (result v128) …)` must
            // answer to SIMD as well as to reference-types. That gate is applied where the type is
            // RESOLVED (`resolve_value_type`, from the `SelectT` arm): a concrete one has no
            // `ValType` until then.
        }
        match instr.op {
            Op::Unreachable => self.set_unreachable(),
            Op::Nop => {}

            Op::Block | Op::Loop | Op::If => {
                // The block type first, then `if`'s condition — wasmparser's order (W5: an `if` naming no
                // type over a non-i32 condition is "unknown type", not a type mismatch).
                let bt = expect_block_type(&instr.imm)?;
                let (pop, push) = self.block_sig(bt)?;
                if instr.op == Op::If {
                    self.pop_expect(V::I32)?;
                }
                self.pop_vals(&pop)?;
                let kind = match instr.op {
                    Op::Block => FrameKind::Block,
                    Op::Loop => FrameKind::Loop,
                    _ => FrameKind::If,
                };
                self.push_ctrl(kind, pop, push)?;
            }
            Op::Else => {
                let frame = self.pop_ctrl()?;
                if frame.kind != FrameKind::If {
                    return Err(ValidateError::MismatchedElse);
                }
                self.local_init.copy_from_slice(&frame.init_snapshot);
                self.push_ctrl(FrameKind::Else, frame.start, frame.end)?;
            }

            // --- Exception handling: the exnref encoding ---
            Op::TryTable => {
                let Imm::TryTable(tt) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let (pop, push) = self.block_sig(tt.block_type)?;
                self.pop_vals(&pop)?;
                // Clone the clauses before pushing: the frame push borrows `self` mutably,
                // and the clauses live in the instruction's immediate.
                let catches = tt.catches.clone();
                // Each clause's target label must accept exactly what the handler pushes: the
                // tag's params, plus an `exnref` for the `_ref` forms.
                //
                // ⚠️⚠️ **Resolved BEFORE the frame is pushed.** `C ⊢ catch ok` is checked in `C`,
                // not in the context the rule extends with the block's label — so `catch_all 0`
                // names the block *enclosing* the try_table. Doing it after made
                // `(func (result exnref) (try_table (catch_all 0)))` valid, because label 0 was
                // the try_table's own empty result instead of the function's `[exnref]`.
                for c in &catches {
                    let lt = self.label_types_at(c.label)?;
                    self.check_catch(c, &lt)?;
                }
                self.push_ctrl(FrameKind::TryTable, pop, push)?;
            }
            Op::Throw => {
                let ft = self
                    .module
                    .tag_type(expect_tag(&instr.imm)?)
                    .ok_or(ValidateError::UndefinedTag)?;
                if !ft.results.is_empty() {
                    return Err(ValidateError::InvalidTag); // tags never produce results
                }
                self.pop_vals(&ft.params)?; // the exception's operands
                self.set_unreachable(); // control transfers; the rest is dead
            }
            Op::ThrowRef => {
                self.pop_expect(V::EXNREF)?;
                self.set_unreachable();
            }

            // --- Exception handling: the legacy encoding ---
            // A `try` opens a block-typed frame; each `catch`/`catch_all` closes the
            // preceding section (which must produce the try's results) and opens a handler
            // starting from the tag's params; `end` closes the construct.
            Op::TryLegacy => {
                let bt = expect_block_type(&instr.imm)?;
                let (pop, push) = self.block_sig(bt)?;
                self.pop_vals(&pop)?;
                self.push_ctrl(FrameKind::TryLegacy, pop, push)?;
            }
            Op::CatchLegacy | Op::CatchAll => {
                let frame = self.pop_ctrl()?;
                if frame.kind != FrameKind::TryLegacy && frame.kind != FrameKind::CatchLegacy {
                    return Err(ValidateError::MismatchedCatch);
                }
                // The handler starts from the try's ENTRY init state: locals set in the body
                // (or in a prior handler) are not guaranteed on the path that reached this
                // catch via a thrown exception — the same rule as `else`.
                self.local_init.copy_from_slice(&frame.init_snapshot);
                let start: Vec<V> = if instr.op == Op::CatchLegacy {
                    let ft = self
                        .module
                        .tag_type(expect_tag(&instr.imm)?)
                        .ok_or(ValidateError::UndefinedTag)?;
                    if !ft.results.is_empty() {
                        return Err(ValidateError::InvalidTag);
                    }
                    ft.params // the caught exception's operands
                } else {
                    Vec::new() // catch_all binds nothing
                };
                self.push_ctrl(FrameKind::CatchLegacy, start, frame.end)?;
            }
            // `delegate l` TERMINATES its `try` — it stands where an `end` would — and re-raises
            // anything the body throws at label `l`, skipping the handlers of every try in
            // between.
            //
            // ⚠️ Refused outright until 2026-08-20, "matching the frozen oracle". The oracle
            // retired on 2026-08-11 and the rationale went with it: a construct refused because
            // some other engine refused it is a deliberate deviation, and T13 has none. The label
            // resolves in the scope OUTSIDE the try, which is why it is read after `pop_ctrl` —
            // `delegate` closes the block, so its own label is not in scope for it.
            Op::Delegate => {
                let l = expect_label(&instr.imm)?;
                let frame = self.pop_ctrl()?;
                if frame.kind != FrameKind::TryLegacy {
                    return Err(ValidateError::MismatchedCatch);
                }
                self.label_types_at(l)?;
                self.local_init.copy_from_slice(&frame.init_snapshot);
                self.push_vals(&frame.end);
            }
            Op::Rethrow => {
                // Re-raise the exception caught `l` levels out: `l` must resolve **to a `catch`
                // handler**, and control transfers, so the rest of the block is dead.
                //
                // ⚠️ The kind check was missing, and without it `rethrow` has nothing to re-raise:
                // `(func (rethrow 0))` and `(func (block (rethrow 0)))` both validated
                // (`legacy/rethrow.wast` calls them "invalid rethrow label"). The label RESOLVING
                // is not the question — every block resolves; the question is whether it caught
                // anything.
                let l = expect_label(&instr.imm)?;
                self.label_types_at(l)?;
                let frame = &self.ctrls[self.ctrls.len() - 1 - l as usize];
                if frame.kind != FrameKind::CatchLegacy {
                    return Err(ValidateError::MismatchedCatch);
                }
                self.set_unreachable();
            }
            Op::End => {
                let frame = self.pop_ctrl()?;
                // An `if` closed without `else` has an implicit empty else branch: its params, left on
                // the stack, must give its results. Judged as wasmparser judges it (`visit_end` pushes
                // an `else` frame, then pops the results from the params) — so a param that is a SUBTYPE
                // of its result is accepted (equality refused `(param (ref $t)) (result (ref null $t))`),
                // and the refusal is in its words.
                if frame.kind == FrameKind::If {
                    let mut stack = frame.start.clone();
                    for &want in frame.end.iter().rev() {
                        match stack.pop() {
                            None => {
                                say(|| alloc::format!("type mismatch: expected {} but nothing on stack", want.wat_name()));
                                return Err(ValidateError::TypeMismatch);
                            }
                            Some(got) if !subtype_of(self.module, got, want) => {
                                note_types(want, got);
                                say(|| alloc::format!("type mismatch: expected {}, found {}", want.wat_name(), got.wat_name()));
                                return Err(ValidateError::TypeMismatch);
                            }
                            Some(_) => {}
                        }
                    }
                    if !stack.is_empty() {
                        say(|| "type mismatch: values remaining on stack at end of block".into());
                        return Err(ValidateError::TypeMismatch);
                    }
                }
                self.local_init.copy_from_slice(&frame.init_snapshot);
                self.push_vals(&frame.end);
            }

            Op::Br => {
                let lt = self.label_types_at(expect_label(&instr.imm)?)?;
                self.pop_vals(&lt)?;
                self.set_unreachable();
            }
            Op::BrIf => {
                self.pop_expect(V::I32)?;
                let lt = self.label_types_at(expect_label(&instr.imm)?)?;
                self.pop_vals(&lt)?;
                self.push_vals(&lt);
            }
            Op::BrTable => {
                self.pop_expect(V::I32)?;
                let Imm::BrTable(bt) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let default_lt = self.label_types_at(bt.default)?;
                for &l in &bt.labels {
                    let lt = self.label_types_at(l)?;
                    // Arity must agree across every target — §3.3.5.8 asks for ONE operand
                    // sequence that satisfies them all. Their element types need NOT be
                    // related to each other: `(unreachable) (br_table 0 1 …)` between an
                    // `f32` block and an `f64` one is valid, because the operands are then
                    // bottom, which is a subtype of both. Comparing labels pairwise instead
                    // of against the operands rejected exactly that (`meet-bottom`).
                    if lt.len() != default_lt.len() {
                        return Err(ValidateError::TypeMismatch);
                    }
                    // Check the operands against this label, then put back EXACTLY what was
                    // popped. Pushing the label's own types instead widened the stack, so a
                    // later target that is *narrower* than an earlier one saw the widened
                    // type and failed — §3.3.5.8 asks each label type to be a supertype of
                    // the OPERANDS, not of the other labels.
                    let mut actual = Vec::with_capacity(lt.len());
                    let mut i = lt.len();
                    while i > 0 {
                        i -= 1;
                        actual.push(self.pop_expect(lt[i])?);
                    }
                    for st in actual.into_iter().rev() {
                        self.push_val(st);
                    }
                }
                self.pop_vals(&default_lt)?;
                self.set_unreachable();
            }
            Op::Return => {
                let results = self.results.to_vec();
                self.pop_vals(&results)?;
                self.set_unreachable();
            }

            Op::Call => {
                let ft = self.funcs.sig(expect_func(&instr.imm)?).ok_or(ValidateError::UndefinedFunc)?;
                self.pop_vals(&ft.params)?;
                self.push_vals(&ft.results);
            }
            Op::CallIndirect => {
                let Imm::CallIndirect(ci) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let tet = self.table_elem_type(ci.table)?;
                if !subtype_of(self.module, tet, V::FUNCREF) {
                    return Err(ValidateError::TypeMismatch);
                }
                let ft = self
                    .module
                    .func_sig_ref(ci.type_index)
                    .ok_or(ValidateError::UndefinedType)?;
                self.pop_expect(self.table_addr_ty(ci.table))?;
                self.pop_vals(&ft.params)?;
                self.push_vals(&ft.results);
            }
            // §3.3.8 tail calls. Two differences from the non-tail twin, and both matter:
            // the callee's results must satisfy **this function's declared results** (the tail call
            // returns to *our* caller, so its type is fixed by our signature and not by what is on
            // the stack), and the instruction ends the block — hence `set_unreachable` rather than
            // pushing results.
            Op::ReturnCall => {
                let ft = self.funcs.sig(expect_func(&instr.imm)?).ok_or(ValidateError::UndefinedFunc)?;
                self.pop_vals(&ft.params)?;
                self.check_tail_results(&ft.results)?;
                self.set_unreachable();
            }
            Op::ReturnCallIndirect => {
                let Imm::CallIndirect(ci) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let tet = self.table_elem_type(ci.table)?;
                if !subtype_of(self.module, tet, V::FUNCREF) {
                    return Err(ValidateError::TypeMismatch);
                }
                let ft = self
                    .module
                    .func_sig_ref(ci.type_index)
                    .ok_or(ValidateError::UndefinedType)?;
                // ⚠️ The TABLE's index type, exactly as in the non-tail twin above. This arm had
                // `V::I32` written out, so on a 64-bit table it refused the valid `i64` index and
                // ACCEPTED an `i32` one — both directions of the same defect. `table64` landed
                // with `table_addr_ty` applied at every other table instruction; a sweep of the
                // whole 64-bit axis (24 instructions × 2 spellings) shows this was the only arm
                // left behind, and no spec-suite file tail-calls through a 64-bit table.
                self.pop_expect(self.table_addr_ty(ci.table))?;
                self.pop_vals(&ft.params)?;
                self.check_tail_results(&ft.results)?;
                self.set_unreachable();
            }
            Op::CallRef => {
                let ti = expect_func(&instr.imm)?;
                let ft = self.module.func_sig_ref(ti).ok_or(ValidateError::UndefinedType)?;
                self.pop_expect(V::concrete_ref(true, RefHeap::Func, ti))?;
                self.pop_vals(&ft.params)?;
                self.push_vals(&ft.results);
            }
            Op::ReturnCallRef => {
                let ti = expect_func(&instr.imm)?;
                let ft = self.module.func_sig_ref(ti).ok_or(ValidateError::UndefinedType)?;
                self.pop_expect(V::concrete_ref(true, RefHeap::Func, ti))?;
                self.pop_vals(&ft.params)?;
                self.check_tail_results(&ft.results)?;
                self.set_unreachable();
            }

            Op::Drop => {
                self.pop_val()?;
            }
            Op::Select => {
                self.pop_expect(V::I32)?;
                let t1 = self.pop_val()?;
                let t2 = self.pop_val()?;
                if is_ref_stack(t1) || is_ref_stack(t2) {
                    say(|| "type mismatch: select only takes integral types".into());
                    return Err(ValidateError::TypeMismatch);
                }
                let rt = match (t1, t2) {
                    (StackType::Unknown, _) => t2,
                    (_, StackType::Unknown) => t1,
                    (StackType::Val(a), StackType::Val(b)) => {
                        if a == b {
                            t1
                        } else {
                            say(|| "type mismatch: select operands have different types".into());
                            return Err(ValidateError::TypeMismatch);
                        }
                    }
                };
                self.push_val(rt);
            }
            Op::SelectT => {
                let Imm::SelectTypes(tys) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                if tys.len() != 1 {
                    return Err(ValidateError::TypeMismatch);
                }
                let t = self.resolve_value_type(tys[0])?;
                self.pop_expect(V::I32)?;
                self.pop_expect(t)?;
                self.pop_expect(t)?;
                self.push_val_t(t);
            }

            Op::TableGet => {
                let ti = expect_table(&instr.imm)?;
                let et = self.table_elem_type(ti)?;
                self.pop_expect(self.table_addr_ty(ti))?;
                self.push_val_t(et);
            }
            Op::TableSet => {
                let ti = expect_table(&instr.imm)?;
                let et = self.table_elem_type(ti)?;
                self.pop_expect(et)?;
                self.pop_expect(self.table_addr_ty(ti))?;
            }
            Op::TableSize => {
                let ti = expect_table(&instr.imm)?;
                self.table_elem_type(ti)?;
                self.push_val_t(self.table_addr_ty(ti));
            }
            Op::TableGrow => {
                let ti = expect_table(&instr.imm)?;
                let et = self.table_elem_type(ti)?;
                let at = self.table_addr_ty(ti);
                self.pop_expect(at)?;
                self.pop_expect(et)?;
                self.push_val_t(at);
            }
            Op::TableFill => {
                let ti = expect_table(&instr.imm)?;
                let et = self.table_elem_type(ti)?;
                let at = self.table_addr_ty(ti);
                self.pop_expect(at)?;
                self.pop_expect(et)?;
                self.pop_expect(at)?;
            }
            Op::TableInit => {
                let Imm::TableInit { elem, table } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let tet = self.table_elem_type(table)?;
                if elem as usize >= self.module.elements.len() {
                    return Err(ValidateError::UndefinedElem);
                }
                if !subtype_of(self.module, self.module.elements[elem as usize].elem_type, tet) {
                    return Err(ValidateError::TypeMismatch);
                }
                // n and the segment offset are always i32 — a segment is not addressed by the
                // table’s index type. Only the DESTINATION is a table address.
                self.pop_expect(V::I32)?; // n
                self.pop_expect(V::I32)?; // src offset into the element segment
                self.pop_expect(self.table_addr_ty(table))?; // dst
            }
            Op::TableCopy => {
                let Imm::TableCopy { dst, src } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                // the source first, then the destination — wasmparser's order
                let st = self.table_elem_type(src)?;
                let dt = self.table_elem_type(dst)?;
                if !subtype_of(self.module, st, dt) {
                    return Err(ValidateError::TypeMismatch);
                }
                // ⚠️ Each operand takes its OWN table’s index type, and `n` takes the NARROWER of
                // the two — copying between a 32- and a 64-bit table is legal, and assuming the
                // two agree is how a mixed copy would be mistyped.
                let (dt_ty, st_ty) = (self.table_addr_ty(dst), self.table_addr_ty(src));
                let n_ty = if dt_ty == V::I64 && st_ty == V::I64 { V::I64 } else { V::I32 };
                self.pop_expect(n_ty)?; // n
                self.pop_expect(st_ty)?; // src offset
                self.pop_expect(dt_ty)?; // dst offset
            }
            Op::ElemDrop => {
                if expect_elem(&instr.imm)? as usize >= self.module.elements.len() {
                    return Err(ValidateError::UndefinedElem);
                }
            }

            Op::MemoryFill => {
                let mi = expect_mem_index(&instr.imm)?;
                self.require_memory(mi)?;
                let at = self.mem_addr_ty(mi);
                self.pop_expect(at)?;
                self.pop_expect(V::I32)?; // fill byte
                self.pop_expect(at)?;
            }
            Op::MemoryCopy => {
                let Imm::MemCopy { dst, src } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                self.require_memory(dst)?;
                self.require_memory(src)?;
                let dt = self.mem_addr_ty(dst);
                let st = self.mem_addr_ty(src);
                let nt = if dt == V::I64 && st == V::I64 {
                    V::I64
                } else {
                    V::I32
                };
                self.pop_expect(nt)?;
                self.pop_expect(st)?;
                self.pop_expect(dt)?;
            }
            Op::MemoryInit => {
                let Imm::MemInit { data, mem } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                self.require_memory(mem)?;
                self.check_data_segment(data)?;
                self.pop_expect(V::I32)?; // n
                self.pop_expect(V::I32)?; // src offset into the segment
                self.pop_expect(self.mem_addr_ty(mem))?; // dst address
            }
            Op::DataDrop => {
                self.check_data_segment(expect_data(&instr.imm)?)?;
            }

            Op::RefNull => {
                let vt = ref_type_val_type(
                    self.module,
                    RefType {
                        nullable: true,
                        heap: expect_ref_type(&instr.imm)?,
                    },
                )?;
                // `ref.null` is the one non-GC instruction that names an arbitrary heap
                // type, so `ref.null any` must answer to GC even though the opcode itself
                // is reference-types.
                gate_val_type(vt, self.features)?;
                self.push_val_t(vt);
            }
            Op::RefIsNull => {
                self.pop_ref()?;
                self.push_val_t(V::I32);
            }
            Op::RefFunc => {
                let fi = expect_func(&instr.imm)?;
                if self.funcs.sig(fi).is_none() {
                    return Err(ValidateError::UndefinedFunc);
                }
                if let Some(set) = self.refs
                    && !set.get(fi as usize).copied().unwrap_or(false) {
                        return Err(ValidateError::UndeclaredFuncRef);
                    }
                // custom-descriptors: `ref.func` of a DEFINED function is EXACT — the function is known
                // to have exactly its declared type. Of an IMPORT it is not: the exporter's function may be
                // a strict subtype ("References to inexact imports are not exact", exact-func-import.wast).
                if let (Some(ti), exact) = self.funcs.decl(fi) {
                    self.push_val_t(if exact {
                        V::exact_ref(false, RefHeap::Func, ti)
                    } else {
                        V::concrete_ref(false, RefHeap::Func, ti)
                    });
                } else {
                    self.push_val_t(V::FUNCREF_NN);
                }
            }
            Op::RefEq => {
                // wasmparser's `pop_maybe_shared_ref`: any reference first ("expected ref but found i64",
                // "expected a type but nothing on stack"), then a subtype of eqref (W5). (Its words for the
                // second — "expected subtype of …" — spell a reference type its own way; not said.)
                for _ in 0..2 {
                    if let StackType::Val(t) = self.pop_ref()?
                        && !subtype_of(self.module, t, V::EQREF) {
                            note_types(V::EQREF, t);
                            return Err(ValidateError::TypeMismatch);
                        }
                }
                self.push_val_t(V::I32);
            }
            Op::RefI31 => {
                self.pop_expect(V::I32)?;
                self.push_val_t(V::I31REF_NN);
            }

            // §: `any.convert_extern : [(ref null1 extern)] → [(ref null1 any)]` and its inverse.
            // **Nullability propagates** — a non-null operand yields a non-null result — so both
            // arms read the type they actually popped instead of pushing the nullable form and
            // letting a valid module be refused for it.
            Op::AnyConvertExtern => match self.pop_expect(V::EXTERNREF)? {
                StackType::Val(v) => {
                    self.push_val_t(if v.is_non_null_ref() { V::ANYREF_NN } else { V::ANYREF });
                }
                StackType::Unknown => self.push_val(StackType::Unknown),
            },
            Op::ExternConvertAny => match self.pop_expect(V::ANYREF)? {
                StackType::Val(v) => {
                    self.push_val_t(if v.is_non_null_ref() {
                        V::EXTERNREF_NN
                    } else {
                        V::EXTERNREF
                    });
                }
                StackType::Unknown => self.push_val(StackType::Unknown),
            },

            // --- WasmGC: struct objects ---
            // A concrete `(ref $t)` is popped as the CONCRETE type, never the family head:
            // popping `structref` would let ANY struct reference satisfy ANY `struct.*`, so
            // `struct.get $b 0` on a `(ref $a)` could reinterpret one field type as another.
            // `subtype_of` already walks the declared supertype chain for concrete pairs.
            Op::StructNew => {
                let ti = expect_gc_type(&instr.imm)?;
                check_plainly_allocatable(self.module, ti)?;
                let fields = self
                    .module
                    .struct_fields(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                for f in fields.iter().rev() {
                    // operands are pushed field 0 first → pop in reverse
                    self.pop_expect(f.storage.unpacked())?;
                }
                self.push_val_t(V::exact_ref(false, RefHeap::Struct, ti));
            }
            Op::StructNewDefault => {
                let ti = expect_gc_type(&instr.imm)?;
                check_plainly_allocatable(self.module, ti)?;
                let fields = self
                    .module
                    .struct_fields(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                if fields.iter().any(|f| f.storage.unpacked().is_non_null_ref()) {
                    return Err(ValidateError::TypeMismatch); // not defaultable
                }
                self.push_val_t(V::exact_ref(false, RefHeap::Struct, ti));
            }
            // custom-descriptors allocation: the fields (for `_desc`), then the DESCRIPTOR on top —
            // an EXACT reference to the type's own descriptor type, since only that describes it.
            Op::StructNewDesc | Op::StructNewDefaultDesc => {
                let ti = expect_gc_type(&instr.imm)?;
                let d = descriptor_of(self.module, ti)?;
                self.pop_expect(V::exact_ref(true, RefHeap::Struct, d))?;
                let fields = self
                    .module
                    .struct_fields(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                if instr.op == Op::StructNewDesc {
                    for f in fields.iter().rev() {
                        self.pop_expect(f.storage.unpacked())?;
                    }
                } else if fields.iter().any(|f| f.storage.unpacked().is_non_null_ref()) {
                    return Err(ValidateError::TypeMismatch); // not defaultable
                }
                self.push_val_t(V::exact_ref(false, RefHeap::Struct, ti));
            }
            // The descriptor of an object of `$t`. EXACT only when the input is: an inexact
            // `(ref $t)` may hold a subtype, whose descriptor is a subtype of `$t`'s. A bottom
            // input (`none`, or unreachable) proves anything, so it counts as exact.
            Op::RefGetDesc => {
                let ti = expect_gc_type(&instr.imm)?;
                let d = descriptor_of(self.module, ti)?;
                let exact = match self.pop_val()? {
                    StackType::Unknown => true,
                    StackType::Val(v) => {
                        if !subtype_of(self.module, v, V::concrete_ref(true, RefHeap::Struct, ti)) {
                            return Err(ValidateError::TypeMismatch);
                        }
                        // 🔒 Exact only for an exact input OF `$t` ITSELF. An exact `$c <: $t` holds
                        // a `$c`, whose descriptor is `$c`'s — a strict subtype of `$t`'s — so typing
                        // the result `(exact $t.desc)` would give a `$d` the static type EXACTLY `$b`:
                        // type confusion. (`ref_get_desc.wast`: "only exact inputs of the inspected
                        // type produce exact outputs" — this read `v.is_exact()` alone until the
                        // corpus refused it.)
                        (v.is_exact() && self.module.types_equal(v.concrete_index(), ti))
                            || !v.is_concrete()
                    }
                };
                self.push_val_t(if exact {
                    V::exact_ref(false, RefHeap::Struct, d)
                } else {
                    V::concrete_ref(false, RefHeap::Struct, d)
                });
            }
            Op::StructGet | Op::StructGetS | Op::StructGetU => {
                let (ti, fi) = expect_gc_field(&instr.imm)?;
                let field = self.struct_field(ti, fi)?;
                require_packing(instr.op == Op::StructGet, field.storage)?;
                self.pop_expect(V::concrete_ref(true, RefHeap::Struct, ti))?;
                self.push_val_t(field.storage.unpacked());
            }
            Op::StructSet => {
                let (ti, fi) = expect_gc_field(&instr.imm)?;
                let field = self.struct_field(ti, fi)?;
                if !field.mutable {
                    return Err(ValidateError::ImmutableField);
                }
                self.pop_expect(field.storage.unpacked())?;
                self.pop_expect(V::concrete_ref(true, RefHeap::Struct, ti))?;
            }

            // --- WasmGC: array objects ---
            Op::ArrayNew => {
                let ti = expect_gc_type(&instr.imm)?;
                let f = self
                    .module
                    .array_field(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                self.pop_expect(V::I32)?; // length
                self.pop_expect(f.storage.unpacked())?; // init value
                self.push_val_t(V::exact_ref(false, RefHeap::Array, ti));
            }
            Op::ArrayNewDefault => {
                let ti = expect_gc_type(&instr.imm)?;
                let f = self
                    .module
                    .array_field(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                if f.storage.unpacked().is_non_null_ref() {
                    return Err(ValidateError::TypeMismatch); // not defaultable
                }
                self.pop_expect(V::I32)?; // length
                self.push_val_t(V::exact_ref(false, RefHeap::Array, ti));
            }
            Op::ArrayNewFixed => {
                let Imm::GcTypeN { type_index, n } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let f = self
                    .module
                    .array_field(type_index)
                    .ok_or(ValidateError::UndefinedType)?;
                // `n` is the module's u32. In reachable code the pops underflow once the stack is spent; in
                // unreachable code every pop below the frame's base yields Unknown without popping, so the loop
                // stops there — linear in the real stack, where it was n per instruction: a 400 KB body of
                // them took 116 s (review H1, 2026-11-24; it replaces the body-length bound, which made the two
                // passes disagree and refused what wasm-tools accepts — review B1).
                for _ in 0..n {
                    let top = self.ctrls.last().ok_or(ValidateError::ControlUnderflow)?;
                    if top.is_unreachable && self.vals.len() == top.height {
                        break;
                    }
                    self.pop_expect(f.storage.unpacked())?;
                }
                self.push_val_t(V::exact_ref(false, RefHeap::Array, type_index));
            }
            Op::ArrayGet | Op::ArrayGetS | Op::ArrayGetU => {
                let ti = expect_gc_type(&instr.imm)?;
                let f = self
                    .module
                    .array_field(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                require_packing(instr.op == Op::ArrayGet, f.storage)?;
                self.pop_expect(V::I32)?; // index
                self.pop_expect(V::concrete_ref(true, RefHeap::Array, ti))?;
                self.push_val_t(f.storage.unpacked());
            }
            Op::ArraySet => {
                let ti = expect_gc_type(&instr.imm)?;
                let f = self
                    .module
                    .array_field(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                if !f.mutable {
                    return Err(ValidateError::ImmutableField);
                }
                self.pop_expect(f.storage.unpacked())?; // value
                self.pop_expect(V::I32)?; // index
                self.pop_expect(V::concrete_ref(true, RefHeap::Array, ti))?;
            }
            Op::ArrayLen => {
                self.pop_expect(V::ARRAYREF)?;
                self.push_val_t(V::I32);
            }
            // --- GC array bulk ops (added 2026-08-19; they had no `Op` at all) ---
            //
            // Operand order below is the SPEC's stack order read bottom-to-top, popped in
            // reverse. Getting it backwards type-checks on same-typed operands and silently
            // swaps them, so each pop is commented with what it is.
            Op::ArrayNewData | Op::ArrayNewElem => {
                let Imm::GcTypeSeg { type_index, seg } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let f = self
                    .module
                    .array_field(type_index)
                    .ok_or(ValidateError::UndefinedType)?;
                if instr.op == Op::ArrayNewData {
                    // A data segment carries bytes, so the element type must be numeric or
                    // vector — never a reference.
                    if f.storage.unpacked().is_ref() {
                        return Err(ValidateError::TypeMismatch);
                    }
                    self.check_data_segment(seg)?;
                } else {
                    if seg as usize >= self.module.elements.len() {
                        return Err(ValidateError::UndefinedElem);
                    }
                    if !subtype_of(
                        self.module,
                        self.module.elements[seg as usize].elem_type,
                        f.storage.unpacked(),
                    ) {
                        return Err(ValidateError::TypeMismatch);
                    }
                }
                self.pop_expect(V::I32)?; // size
                self.pop_expect(V::I32)?; // offset into the segment
                self.push_val_t(V::exact_ref(false, RefHeap::Array, type_index));
            }
            Op::ArrayFill => {
                let ti = expect_gc_type(&instr.imm)?;
                let f = self
                    .module
                    .array_field(ti)
                    .ok_or(ValidateError::UndefinedType)?;
                if !f.mutable {
                    return Err(ValidateError::ImmutableField);
                }
                self.pop_expect(V::I32)?; // size
                self.pop_expect(f.storage.unpacked())?; // fill value
                self.pop_expect(V::I32)?; // offset
                self.pop_expect(V::concrete_ref(true, RefHeap::Array, ti))?; // array
            }
            Op::ArrayCopy => {
                let Imm::GcArrayCopy { dst, src } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let df = self.module.array_field(dst).ok_or(ValidateError::UndefinedType)?;
                let sf = self.module.array_field(src).ok_or(ValidateError::UndefinedType)?;
                if !df.mutable {
                    return Err(ValidateError::ImmutableField);
                }
                // §: the source element type must be a subtype of the destination's — as
                // STORAGE types, not as their unpacked projections.
                //
                // ⚠️⚠️ `unpacked()` maps both `i8` and `i16` onto `i32`, so comparing the
                // projections accepts `array.copy` between an `i8` array and an `i16` one.
                // That is *an encoding chosen to make EXECUTION agree erasing the distinction
                // VALIDATION runs on* (`best-practices.md` §3A.2) — and it was caught by
                // `array_copy.wast`'s "array types do not match" case, which this arm accepted
                // on its first run. **Packing is part of the field type; compare it.**
                let compatible = match (sf.storage, df.storage) {
                    (StorageType::I8, StorageType::I8) | (StorageType::I16, StorageType::I16) => {
                        true
                    }
                    (StorageType::Val(s), StorageType::Val(d)) => subtype_of(self.module, s, d),
                    // A packed field and an unpacked one are never compatible in either
                    // direction, whatever their projections say.
                    _ => false,
                };
                if !compatible {
                    return Err(ValidateError::TypeMismatch);
                }
                self.pop_expect(V::I32)?; // size
                self.pop_expect(V::I32)?; // src offset
                self.pop_expect(V::concrete_ref(true, RefHeap::Array, src))?; // src array
                self.pop_expect(V::I32)?; // dst offset
                self.pop_expect(V::concrete_ref(true, RefHeap::Array, dst))?; // dst array
            }
            Op::ArrayInitData | Op::ArrayInitElem => {
                let Imm::GcTypeSeg { type_index, seg } = instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let f = self
                    .module
                    .array_field(type_index)
                    .ok_or(ValidateError::UndefinedType)?;
                if !f.mutable {
                    return Err(ValidateError::ImmutableField);
                }
                if instr.op == Op::ArrayInitData {
                    if f.storage.unpacked().is_ref() {
                        return Err(ValidateError::TypeMismatch);
                    }
                    self.check_data_segment(seg)?;
                } else {
                    if seg as usize >= self.module.elements.len() {
                        return Err(ValidateError::UndefinedElem);
                    }
                    if !subtype_of(
                        self.module,
                        self.module.elements[seg as usize].elem_type,
                        f.storage.unpacked(),
                    ) {
                        return Err(ValidateError::TypeMismatch);
                    }
                }
                self.pop_expect(V::I32)?; // size
                self.pop_expect(V::I32)?; // src offset into the segment
                self.pop_expect(V::I32)?; // dst offset into the array
                self.pop_expect(V::concrete_ref(true, RefHeap::Array, type_index))?; // array
            }

            // --- SIMD (the `0xFD` v128 family) ---
            Op::Simd => {
                let Imm::Simd(s) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let sg = simd_sig(s.sub);
                // A lane index past its shape's lanes, in wasmparser's words and at its moment (W5): a
                // lane op's before its operands are popped (after its memarg's checks), a shuffle's after.
                let lane_out = |lane: u8, lanes: u8| {
                    if lane >= lanes {
                        say(|| "SIMD index out of bounds".into());
                        return Err(ValidateError::Decode(DecodeError::SimdIndexOutOfBounds));
                    }
                    Ok(())
                };
                if (0x15..=0x22).contains(&s.sub) {
                    lane_out(s.lane, opcode::simd_lane_count(s.sub))?;
                }
                if opcode::simd_is_memory_op(s.sub) {
                    // A memory-touching SIMD op needs a memory to exist, its memarg index in
                    // range (multi-memory), and its alignment within the natural maximum.
                    let mi = s.mem.memory;
                    if u32::from(s.mem.alignment) > opcode::simd_natural_align_log2(s.sub) {
                        return Err(ValidateError::InvalidAlignment);
                    }
                    self.require_memory(mi)?;
                    self.check_mem_offset(mi, s.mem.offset)?;
                    if (0x54..=0x5b).contains(&s.sub) {
                        lane_out(s.lane, opcode::simd_lane_count(s.sub))?;
                    }
                    // memory64: the address operand is the memory's index type, not the
                    // `i32` baked into `simd_sig`. `pop[0]` is always the address — pop the
                    // trailing v128 value(s) top-first, then it.
                    let at = self.mem_addr_ty(mi);
                    let mut k = sg.pop.len();
                    while k > 1 {
                        k -= 1;
                        self.pop_expect(sg.pop[k])?;
                    }
                    self.pop_expect(at)?;
                    self.push_vals(sg.push);
                } else {
                    self.pop_vals(sg.pop)?;
                    if s.sub == 0x0d {
                        // i8x16.shuffle: each byte selects one of the two operands' 32 lanes
                        for b in s.bytes.to_le_bytes() {
                            lane_out(b, 32)?;
                        }
                    }
                    self.push_vals(sg.push);
                }
            }

            // --- Threads / atomics (the `0xFE` family) ---
            Op::Atomic => {
                let Imm::Atomic(a) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let sub = a.sub;
                if sub == 0x03 {
                    return Ok(()); // atomic.fence: no memory, no operands
                }
                // Every other atomic op touches memory and MUST be naturally aligned — the
                // alignment is exact here, not a maximum as it is for scalar/SIMD access.
                if u32::from(a.mem.alignment) != opcode::atomic_natural_align_log2(sub) {
                    return Err(ValidateError::InvalidAlignment);
                }
                self.require_memory(a.mem.memory)?;
                self.check_mem_offset(a.mem.memory, a.mem.offset)?;
                // memory64: the ADDRESS operand (the deepest one) takes the memory's type.
                let adt = self.mem_addr_ty(a.mem.memory);
                match sub {
                    0x00 => {
                        // notify: [addr, count] -> [i32]
                        self.pop_expect(V::I32)?;
                        self.pop_expect(adt)?;
                        self.push_val_t(V::I32);
                    }
                    0x01 => {
                        // wait32: [addr, i32, i64] -> [i32]
                        self.pop_expect(V::I64)?;
                        self.pop_expect(V::I32)?;
                        self.pop_expect(adt)?;
                        self.push_val_t(V::I32);
                    }
                    0x02 => {
                        // wait64: [addr, i64, i64] -> [i32]
                        self.pop_expect(V::I64)?;
                        self.pop_expect(V::I64)?;
                        self.pop_expect(adt)?;
                        self.push_val_t(V::I32);
                    }
                    0x10..=0x16 => {
                        // atomic load: [addr] -> [T]
                        self.pop_expect(adt)?;
                        self.push_val_t(atomic_val_type(sub));
                    }
                    0x17..=0x1d => {
                        // atomic store: [addr, T] -> []
                        self.pop_expect(atomic_val_type(sub))?;
                        self.pop_expect(adt)?;
                    }
                    0x1e..=0x47 => {
                        // rmw: [addr, T] -> [T]
                        let t = atomic_val_type(sub);
                        self.pop_expect(t)?;
                        self.pop_expect(adt)?;
                        self.push_val_t(t);
                    }
                    0x48..=0x4e => {
                        // cmpxchg: [addr, expected, replacement] -> [T]
                        let t = atomic_val_type(sub);
                        self.pop_expect(t)?;
                        self.pop_expect(t)?;
                        self.pop_expect(adt)?;
                        self.push_val_t(t);
                    }
                    _ => return Err(ValidateError::UnsupportedValidation),
                }
            }

            // --- WasmGC: casts ---
            // Spec: `ref.test rt : [rt'] -> [i32]` with `rt <: rt'` — operand and target
            // must share a TOP type, so `ref.test (ref func)` on an `externref` is invalid.
            // `[any-ish, desc] -> rt`: the descriptor on top, then the value, cast by descriptor
            // IDENTITY at run time (see `interp::desc_eq_matches`).
            Op::RefCastDescEq => {
                let rt = expect_ref_cast(&instr.imm)?;
                let target = ref_type_val_type(self.module, rt)?;
                self.pop_expect(desc_operand_type(self.module, rt)?)?;
                self.pop_expect(target.ref_heap().top().val_type(true))?;
                self.push_val_t(target);
            }
            Op::RefTest | Op::RefCastOp => {
                let target = ref_type_val_type(self.module, expect_ref_cast(&instr.imm)?)?;
                self.pop_expect(target.ref_heap().top().val_type(true))?;
                if instr.op == Op::RefTest {
                    self.push_val_t(V::I32);
                } else {
                    self.push_val_t(target);
                }
            }
            // The label carries `[t* rt]`; the operand is `[t* src]`. `br_on_cast` branches
            // when the ref matches `dst` and falls through otherwise; `br_on_cast_fail` is
            // the mirror. `dst` must be a subtype of `src` (a downcast).
            // The desc-eq branches are these two with ONE extra operand — the descriptor, on top —
            // and the same edge typing. Shared rather than copied: the `rt1 \ rt2` difference below
            // was once wrong on one of two copies (see its note), and a third copy would be a third
            // chance.
            Op::BrOnCast | Op::BrOnCastFail | Op::BrOnCastDescEq | Op::BrOnCastDescEqFail => {
                let Imm::BrCast(bc) = &instr.imm else {
                    return Err(ValidateError::UnsupportedValidation);
                };
                let opcode::BrCast { label, src, dst } = **bc;
                if matches!(instr.op, Op::BrOnCastDescEq | Op::BrOnCastDescEqFail) {
                    self.pop_expect(desc_operand_type(self.module, dst)?)?;
                }
                let src_vt = ref_type_val_type(self.module, src)?;
                let dst_vt = ref_type_val_type(self.module, dst)?;
                // The GC rule is a DOWNCAST: `dst <: src`. custom-descriptors RELAXES it to "the same
                // hierarchy" — `br_on_cast 0 eqref anyref` and `… structref arrayref` become valid,
                // `… (ref null any) (ref null func)` stays invalid. wasm-tools gates the relaxation on
                // the feature, and so does this: the core `br_on_cast.wast` asserts the strict rule,
                // the proposal's copy the relaxed one. The desc-eq branches exist only with the
                // proposal, so they always take the relaxed rule.
                let relaxed = self.features.has(Feature::CustomDescriptors)
                    || matches!(instr.op, Op::BrOnCastDescEq | Op::BrOnCastDescEqFail);
                let ok = if relaxed {
                    dst_vt.ref_heap().top() == src_vt.ref_heap().top()
                } else {
                    subtype_of(self.module, dst_vt, src_vt)
                };
                if !ok {
                    return Err(ValidateError::TypeMismatch);
                }
                let lt = self.label_types_at(label)?;
                if lt.is_empty() {
                    return Err(ValidateError::TypeMismatch);
                }
                // The reference-type **difference** `rt1 \ rt2`: whichever path does NOT get the
                // match gets this. A *nullable* `dst` swallows null on the matching path, so the
                // other path's reference is non-null; a non-null `dst` leaves `src`'s nullability
                // alone.
                //
                // ⚠️ **One expression, used by both instructions.** It was written out only for
                // `br_on_cast`'s fall-through, and `br_on_cast_fail`'s branch — the *same* edge
                // of the same instruction pair — carried a plain `src` instead. That refuses
                // `br_on_cast_fail $l (ref null any) (ref null struct)` into a label typed
                // `(ref any)`, which is the canonical null-splitting idiom the instruction exists
                // for (`br_on_cast_fail.wast`'s `null-diff`). It errs in the *refusing* direction,
                // so nothing ran wrong — and it stayed hidden because the whole module was
                // unbuildable for want of `any.convert_extern` until S1 landed.
                let diff = if dst_vt.is_non_null_ref() {
                    src_vt
                } else {
                    src_vt.non_null()
                };
                // What the branch carries: `dst` for br_on_cast (it fires on a match), the
                // difference for br_on_cast_fail (it fires on a miss).
                let on_match = matches!(instr.op, Op::BrOnCast | Op::BrOnCastDescEq);
                let carried = if on_match { dst_vt } else { diff };
                if !subtype_of(self.module, carried, lt[lt.len() - 1]) {
                    return Err(ValidateError::TypeMismatch);
                }
                let prefix = lt[..lt.len() - 1].to_vec(); // t*
                self.pop_expect(src_vt)?; // the ref operand (top)
                self.pop_vals(&prefix)?;
                self.push_vals(&prefix);
                // Fall-through is the mirror: the difference for br_on_cast, the narrowed `dst`
                // for br_on_cast_fail.
                self.push_val_t(if on_match { diff } else { dst_vt });
            }
            Op::I31GetS | Op::I31GetU => {
                self.pop_expect(V::I31REF)?;
                self.push_val_t(V::I32);
            }
            Op::RefAsNonNull => match self.pop_ref()? {
                StackType::Val(v) => self.push_val_t(v.non_null()),
                StackType::Unknown => self.push_val(StackType::Unknown),
            },
            Op::BrOnNull => {
                let r = self.pop_ref()?;
                let lt = self.label_types_at(expect_label(&instr.imm)?)?;
                self.pop_vals(&lt)?;
                self.push_vals(&lt);
                match r {
                    StackType::Val(v) => self.push_val_t(v.non_null()),
                    StackType::Unknown => self.push_val(StackType::Unknown),
                }
            }
            // §: `C.labels[l] = [t'* (ref ht)]` ⊢ `br_on_non_null l : [t'* (ref null ht)] → [t'*]`
            //
            // ⚠️⚠️ **The operand is the NULLABLE form of the label's last type.** Popping the
            // label types wholesale — which is what this arm did until 2026-08-19 — demands
            // `(ref ht)` from a stack holding `(ref null ht)` and rejects **the canonical idiom
            // the instruction exists for**: take a nullable reference, branch with it made
            // non-null, fall through when it was null. `br_on_non_null.wast`'s `$n` and `$n2`
            // are exactly that shape.
            //
            // 🎓 The stack *effect* was already right (pop all, push all, pop the ref), so the
            // arm looked plausible and the defect was purely in the type it demanded. **A wrong
            // TYPE with a right ARITY passes every shape check** — and it errs in the refusing
            // direction, which is why nothing silently miscompiled and why it survived: a
            // rejected valid module is a failing assertion, never a wrong answer.
            Op::BrOnNonNull => {
                let lt = self.label_types_at(expect_label(&instr.imm)?)?;
                let Some((last, init)) = lt.split_last() else {
                    say(|| "type mismatch: br_on_non_null target has no label types".into());
                    return Err(ValidateError::TypeMismatch);
                };
                if !last.is_ref() {
                    say(|| "type mismatch: br_on_non_null target does not end with heap type".into());
                    return Err(ValidateError::TypeMismatch);
                }
                // The reference the branch would carry, in its nullable form.
                self.pop_expect(last.nullable())?;
                // …then the values the label carries alongside it, which the fall-through
                // path keeps.
                self.pop_vals(init)?;
                self.push_vals(init);
            }

            Op::LocalGet => {
                let i = expect_local(&instr.imm)?;
                let t = self.local_at(i)?;
                // ⚠️ **No exemption for unreachable code.** `unreachable` makes the value stack
                // polymorphic; it does not set locals, and §3.3.5's rule reads the local-init
                // context either way. The `!self.top_unreachable()` clause here accepted
                // `(func (local (ref func)) unreachable local.get 0 drop)`, which wasm-tools and
                // wasmtime 48 both refuse — "uninitialized local: 0", at the same offset.
                if t.is_non_null_ref() && !self.local_init[i as usize] {
                    return Err(ValidateError::UninitializedLocal);
                }
                self.push_val_t(t);
            }
            Op::LocalSet => {
                let i = expect_local(&instr.imm)?;
                let t = self.local_at(i)?;
                self.pop_expect(t)?;
                self.local_init[i as usize] = true;
            }
            Op::LocalTee => {
                let i = expect_local(&instr.imm)?;
                let t = self.local_at(i)?;
                self.pop_expect(t)?;
                self.local_init[i as usize] = true;
                self.push_val_t(t);
            }
            Op::GlobalGet => {
                let g = self
                    .module
                    .globals
                    .get(expect_global(&instr.imm)? as usize)
                    .ok_or(ValidateError::UndefinedGlobal)?;
                self.push_val_t(g.content);
            }
            Op::GlobalSet => {
                let g = *self
                    .module
                    .globals
                    .get(expect_global(&instr.imm)? as usize)
                    .ok_or(ValidateError::UndefinedGlobal)?;
                if !g.mutable {
                    return Err(ValidateError::ImmutableGlobal);
                }
                self.pop_expect(g.content)?;
            }

            // Loads/stores, memory.size/grow, and the numeric/compare/convert/const ops.
            _ => match &instr.imm {
                Imm::Mem(ma) => {
                    // the alignment first, then the memory — wasmparser's order (`check_memarg`)
                    if u32::from(ma.alignment) > opcode::natural_align_log2(instr.op) {
                        return Err(ValidateError::InvalidAlignment);
                    }
                    self.require_memory(ma.memory)?;
                    self.check_mem_offset(ma.memory, ma.offset)?;
                    let s = simple_sig(instr.op).ok_or(ValidateError::UnsupportedValidation)?;
                    let at = self.mem_addr_ty(ma.memory);
                    // pop trailing value(s) top-first, then the address as `at`
                    let mut k = s.pop.len();
                    while k > 1 {
                        k -= 1;
                        self.pop_expect(s.pop[k])?;
                    }
                    self.pop_expect(at)?;
                    self.push_vals(s.push);
                }
                Imm::MemIndex(mi) => {
                    self.require_memory(*mi)?;
                    let at = self.mem_addr_ty(*mi);
                    if instr.op == Op::MemoryGrow {
                        self.pop_expect(at)?;
                    }
                    self.push_val_t(at);
                }
                _ => {
                    let s = simple_sig(instr.op).ok_or(ValidateError::UnsupportedValidation)?;
                    self.pop_vals(s.pop)?;
                    self.push_vals(s.push);
                }
            },
        }
        Ok(())
    }
}

// --- Immediate extractors (decode guarantees op↔imm correspondence) ----------

fn expect_label(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Label(l) = imm {
        Ok(*l)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_func(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Func(f) = imm {
        Ok(*f)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_local(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Local(l) = imm {
        Ok(*l)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_global(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Global(g) = imm {
        Ok(*g)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_table(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Table(t) = imm {
        Ok(*t)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_elem(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Elem(e) = imm {
        Ok(*e)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_data(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Data(d) = imm {
        Ok(*d)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_mem_index(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::MemIndex(m) = imm {
        Ok(*m)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_gc_type(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::GcType(t) = imm {
        Ok(*t)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_gc_field(imm: &Imm) -> ValidateResult<(u32, u32)> {
    if let Imm::GcField { type_index, field } = imm {
        Ok((*type_index, *field))
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_ref_cast(imm: &Imm) -> ValidateResult<RefType> {
    if let Imm::RefCast(rt) = imm {
        Ok(*rt)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}

/// A packed (`i8`/`i16`) field must be read with the sign-aware `*_get_s`/`*_get_u`; an
/// unpacked one must be read with the plain `*.get`. `plain` says which form this op is.
fn require_packing(plain: bool, storage: crate::module::StorageType) -> ValidateResult<()> {
    let is_packed = !matches!(storage, crate::module::StorageType::Val(_));
    if plain == is_packed {
        return Err(ValidateError::TypeMismatch);
    }
    Ok(())
}

fn expect_tag(imm: &Imm) -> ValidateResult<u32> {
    if let Imm::Tag(t) = imm {
        Ok(*t)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_block_type(imm: &Imm) -> ValidateResult<opcode::BlockType> {
    if let Imm::BlockType(bt) = imm {
        Ok(*bt)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}
fn expect_ref_type(imm: &Imm) -> ValidateResult<HeapType> {
    if let Imm::RefType(ht) = imm {
        Ok(*ht)
    } else {
        Err(ValidateError::UnsupportedValidation)
    }
}

// --- Subtyping + signatures --------------------------------------------------

fn is_ref_stack(st: StackType) -> bool {
    matches!(st, StackType::Val(v) if v.is_ref())
}

/// The value type of a cast/ref target reference type.
fn ref_type_val_type(module: &Module, rt: RefType) -> ValidateResult<V> {
    let head = module.ref_head(rt.heap)?;
    Ok(match rt.heap {
        HeapType::Concrete(ti) => V::concrete_ref(rt.nullable, head, ti),
        HeapType::Exact(ti) => V::exact_ref(rt.nullable, head, ti),
        _ => head.val_type(rt.nullable),
    })
}

/// Is `sub` a subtype of `sup` (operand matching)? Identical types match; reference
/// subtyping follows the WasmGC hierarchy on the heap type combined with nullability
/// (`(ref t) <: (ref null t)`).
fn subtype_of<T: TypeSpace + ?Sized>(module: &T, sub: V, sup: V) -> bool {
    if sub == sup {
        return true;
    }
    if !sub.is_ref() || !sup.is_ref() {
        return false;
    }
    if sup.is_non_null_ref() && !sub.is_non_null_ref() {
        return false;
    }
    if sub.is_concrete() && sup.is_concrete() {
        // 🔒 custom-descriptors: an EXACT target admits exactly its own type. Only another exact
        // reference to the SAME canonical type satisfies it — never a subtype, and never an inexact
        // reference to the same type (which may hold a subtype at run time). Answering this with the
        // supertype walk below is type confusion: the value's type would be one it proved it did not
        // have. An inexact target is unchanged, and an exact source is below it like any other.
        if sup.is_exact() {
            return sub.is_exact() && module.types_equal(sub.concrete_index(), sup.concrete_index());
        }
        return module.is_subtype(sub.concrete_index(), sup.concrete_index());
    }
    if sub.is_concrete() {
        return sub.ref_heap().is_subtype_of(sup.ref_heap());
    }
    if sup.is_concrete() {
        // A concrete type's only abstract subtype is the BOTTOM of its hierarchy: `none` for
        // struct/array, `nofunc` for a func type. ⚠️ This listed only `none`, because `nofunc`
        // did not exist as a type — it parsed as `funcref`, which is not a subtype of anything
        // concrete, so `(global (ref null $t) (ref.null nofunc))` was refused.
        return sub.ref_heap() == RefHeap::None && sup.ref_heap() != RefHeap::Func
            || sub.ref_heap() == RefHeap::NoFunc && sup.ref_heap() == RefHeap::Func;
    }
    sub.ref_heap().is_subtype_of(sup.ref_heap())
}

pub(crate) struct Sig {
    pub(crate) pop: &'static [V],
    pub(crate) push: &'static [V],
}
const fn sig(pop: &'static [V], push: &'static [V]) -> Sig {
    Sig { pop, push }
}

const EMPTY: &[V] = &[];
const I32_1: &[V] = &[V::I32];
const I32_2: &[V] = &[V::I32, V::I32];
const I64_1: &[V] = &[V::I64];
const I64_2: &[V] = &[V::I64, V::I64];
/// Four i64 halves: the two 128-bit operands of `i64.add128` / `i64.sub128`.
const I64_4: &[V] = &[V::I64, V::I64, V::I64, V::I64];
const F32_1: &[V] = &[V::F32];
const F32_2: &[V] = &[V::F32, V::F32];
const F64_1: &[V] = &[V::F64];
const F64_2: &[V] = &[V::F64, V::F64];
const V128_1: &[V] = &[V::V128];
const V128_2: &[V] = &[V::V128, V::V128];
const V128_3: &[V] = &[V::V128, V::V128, V::V128];
const V128_SHIFT: &[V] = &[V::V128, V::I32];
const ADDR_V128: &[V] = &[V::I32, V::V128];
const V128_I32: &[V] = &[V::V128, V::I32];
const V128_I64: &[V] = &[V::V128, V::I64];
const V128_F32: &[V] = &[V::V128, V::F32];
const V128_F64: &[V] = &[V::V128, V::F64];
const STORE_I64: &[V] = &[V::I32, V::I64];
const STORE_F32: &[V] = &[V::I32, V::F32];
const STORE_F64: &[V] = &[V::I32, V::F64];

/// Value-type signature of a `0xFD` SIMD sub-opcode. Memory ops list an `i32` address as
/// `pop[0]`; the caller substitutes the memory's real index type (memory64).
///
/// The arity here must match the interpreter's, since both sides agree that a `v128` is a
/// single operand (wasmrt's 128-bit value slot — see `interp.rs`).
pub(crate) fn simd_sig(sub: u32) -> Sig {
    match sub {
        0x00..=0x0a | 0x5c | 0x5d => sig(I32_1, V128_1), // loads: addr -> v128
        0x0b => sig(ADDR_V128, EMPTY),                   // v128.store
        0x54..=0x57 => sig(ADDR_V128, V128_1),           // load lane
        0x58..=0x5b => sig(ADDR_V128, EMPTY),            // store lane
        0x0c => sig(EMPTY, V128_1),                      // v128.const
        0x0d | 0x0e => sig(V128_2, V128_1),              // shuffle / swizzle
        0x0f..=0x11 => sig(I32_1, V128_1),               // i8/i16/i32 splat
        0x12 => sig(I64_1, V128_1),                      // i64x2.splat
        0x13 => sig(F32_1, V128_1),                      // f32x4.splat
        0x14 => sig(F64_1, V128_1),                      // f64x2.splat
        0x15 | 0x16 | 0x18 | 0x19 | 0x1b => sig(V128_1, I32_1), // extract_lane -> i32
        0x1d => sig(V128_1, I64_1),
        0x1f => sig(V128_1, F32_1),
        0x21 => sig(V128_1, F64_1),
        0x17 | 0x1a | 0x1c => sig(V128_I32, V128_1), // replace_lane
        0x1e => sig(V128_I64, V128_1),
        0x20 => sig(V128_F32, V128_1),
        0x22 => sig(V128_F64, V128_1),
        0x23..=0x4c => sig(V128_2, V128_1), // comparisons
        0x4d => sig(V128_1, V128_1),        // v128.not
        0x4e..=0x51 => sig(V128_2, V128_1), // and / andnot / or / xor
        // bitselect + relaxed madd/nmadd/laneselect/dot_add
        0x52 | 0x105..=0x10c | 0x113 => sig(V128_3, V128_1),
        0x53 | 0x63 | 0x83 | 0xa3 | 0xc3 => sig(V128_1, I32_1), // any_true / all_true
        0x64 | 0x84 | 0xa4 | 0xc4 => sig(V128_1, I32_1),        // bitmask
        0x6b..=0x6d | 0x8b..=0x8d | 0xab..=0xad | 0xcb..=0xcd => sig(V128_SHIFT, V128_1),
        // unary v128 -> v128: abs/neg/popcnt, sqrt, ceil/floor/trunc/nearest, extend
        // low/high, extadd_pairwise, int<->float convert, trunc_sat, promote/demote
        // (incl. relaxed_trunc).
        0x60..=0x62
        | 0x67..=0x6a
        | 0x74
        | 0x75
        | 0x7a
        | 0x7c..=0x7f
        | 0x80
        | 0x81
        | 0x87..=0x8a
        | 0x94
        | 0xa0
        | 0xa1
        | 0xa7..=0xaa
        | 0xc0
        | 0xc1
        | 0xc7..=0xca
        | 0x5e
        | 0x5f
        | 0xe0
        | 0xe1
        | 0xe3
        | 0xec
        | 0xed
        | 0xef
        | 0xf8..=0xff
        | 0x101..=0x104 => sig(V128_1, V128_1),
        // default: binary lane arithmetic (incl. relaxed swizzle/min/max/q15/dot)
        _ => sig(V128_2, V128_1),
    }
}

/// The value type a `0xFE` atomic sub-opcode loads/stores/exchanges.
fn atomic_val_type(sub: u32) -> V {
    match sub {
        0x10 | 0x12 | 0x13 | 0x17 | 0x19 | 0x1a => V::I32, // i32 loads/stores (full/8/16)
        0x11 | 0x14 | 0x15 | 0x16 | 0x18 | 0x1b | 0x1c | 0x1d => V::I64, // i64 loads/stores
        // rmw/cmpxchg in groups of 7: [i32.full, i64.full, i32.8, i32.16, i64.8, i64.16,
        // i64.32] — positions 0, 2, 3 are i32; the rest i64.
        _ => match (sub.wrapping_sub(0x1e)) % 7 {
            0 | 2 | 3 => V::I32,
            _ => V::I64,
        },
    }
}

/// Fixed value-type signature for the numeric / comparison / conversion / const / load /
/// store / memory opcodes. `None` for opcodes handled specially in [`FuncValidator::step`].
fn simple_sig(op: Op) -> Option<Sig> {
    // 🔒 **The INTERNAL tags first, matched by VARIANT.** Their values are above `0xff` and are
    // an implementation detail — writing them as literals in the numeric table below would couple
    // this to a number that is free to move, which is how they came to sit inside the wire byte
    // space in the first place.
    match op {
        // Saturating truncation — real encoding `0xFC 0x00`–`0x07`.
        Op::I32TruncSatF32S | Op::I32TruncSatF32U => return Some(sig(F32_1, I32_1)),
        Op::I32TruncSatF64S | Op::I32TruncSatF64U => return Some(sig(F64_1, I32_1)),
        Op::I64TruncSatF32S | Op::I64TruncSatF32U => return Some(sig(F32_1, I64_1)),
        Op::I64TruncSatF64S | Op::I64TruncSatF64U => return Some(sig(F64_1, I64_1)),
        // Wide arithmetic — `0xFC 0x13`–`0x16`. A 128-bit value is a PAIR of i64s, so
        // `add128`/`sub128` take four and return two, and `mul_wide_*` take two and return two.
        // ⚠️ Arity is all the score can see here: the halves being TRANSPOSED type-checks
        // perfectly and returns wrong numbers, which is pinned by a wrong-answer test instead.
        Op::I64Add128 | Op::I64Sub128 => return Some(sig(I64_4, I64_2)),
        Op::I64MulWideS | Op::I64MulWideU => return Some(sig(I64_2, I64_2)),
        _ => {}
    }
    // Everything below is a real single-byte opcode, keyed by its wire byte.
    Some(match op as u16 {
        // Comparisons
        0x45 => sig(I32_1, I32_1),        // i32.eqz
        0x46..=0x4f => sig(I32_2, I32_1), // i32 compares
        0x50 => sig(I64_1, I32_1),        // i64.eqz
        0x51..=0x5a => sig(I64_2, I32_1),
        0x5b..=0x60 => sig(F32_2, I32_1),
        0x61..=0x66 => sig(F64_2, I32_1),
        // Numeric
        0x67..=0x69 => sig(I32_1, I32_1),
        0x6a..=0x78 => sig(I32_2, I32_1),
        0x79..=0x7b => sig(I64_1, I64_1),
        0x7c..=0x8a => sig(I64_2, I64_1),
        0x8b..=0x91 => sig(F32_1, F32_1),
        0x92..=0x98 => sig(F32_2, F32_1),
        0x99..=0x9f => sig(F64_1, F64_1),
        0xa0..=0xa6 => sig(F64_2, F64_1),
        // Conversions
        0xa7 => sig(I64_1, I32_1),
        0xa8 | 0xa9 => sig(F32_1, I32_1),
        0xaa | 0xab => sig(F64_1, I32_1),
        0xac | 0xad => sig(I32_1, I64_1),
        0xae | 0xaf => sig(F32_1, I64_1),
        0xb0 | 0xb1 => sig(F64_1, I64_1),
        0xb2 | 0xb3 => sig(I32_1, F32_1),
        0xb4 | 0xb5 => sig(I64_1, F32_1),
        0xb6 => sig(F64_1, F32_1),
        0xb7 | 0xb8 => sig(I32_1, F64_1),
        0xb9 | 0xba => sig(I64_1, F64_1),
        0xbb => sig(F32_1, F64_1),
        0xbc => sig(F32_1, I32_1),
        0xbd => sig(F64_1, I64_1),
        0xbe => sig(I32_1, F32_1),
        0xbf => sig(I64_1, F64_1),
        // Sign extension
        0xc0 | 0xc1 => sig(I32_1, I32_1),
        0xc2..=0xc4 => sig(I64_1, I64_1),
        // Constants
        0x41 => sig(EMPTY, I32_1),
        0x42 => sig(EMPTY, I64_1),
        0x43 => sig(EMPTY, F32_1),
        0x44 => sig(EMPTY, F64_1),
        // Loads: [i32 addr] -> [value]
        0x28 | 0x2c | 0x2d | 0x2e | 0x2f => sig(I32_1, I32_1),
        0x29 | 0x30 | 0x31 | 0x32 | 0x33 | 0x34 | 0x35 => sig(I32_1, I64_1),
        0x2a => sig(I32_1, F32_1),
        0x2b => sig(I32_1, F64_1),
        // Stores: [i32 addr, value] -> []
        0x36 | 0x3a | 0x3b => sig(I32_2, EMPTY),
        0x37 | 0x3c | 0x3d | 0x3e => sig(STORE_I64, EMPTY),
        0x38 => sig(STORE_F32, EMPTY),
        0x39 => sig(STORE_F64, EMPTY),
        // Memory
        0x3f => sig(EMPTY, I32_1), // memory.size
        0x40 => sig(I32_1, I32_1), // memory.grow
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::decode;

    /// A module of one `() -> ()` function whose body is `code` (no locals, then `end`), with one
    /// memory and — `table` — one funcref table. Returns the bytes and the offset of `code[0]`.
    fn one_body(code: &[u8], table: bool) -> (Vec<u8>, u32) {
        let mut v = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        v.extend_from_slice(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00]);
        if table {
            v.extend_from_slice(&[0x04, 0x04, 0x01, 0x70, 0x00, 0x01]);
        }
        v.extend_from_slice(&[0x05, 0x03, 0x01, 0x00, 0x01]);
        let body_len = u8::try_from(code.len() + 2).unwrap();
        v.extend_from_slice(&[0x0a, body_len + 2, 0x01, body_len, 0x00]);
        let at = u32::try_from(v.len()).unwrap();
        v.extend_from_slice(code);
        v.push(0x0b);
        (v, at)
    }

    /// Validate under `features` minus `off`; the error and its recorded offset.
    fn refusal(code: &[u8], table: bool, off: fn(&mut Features)) -> (ValidateResult<()>, Option<u32>, u32) {
        let (bytes, at) = one_body(code, table);
        let mut f = Features::all();
        off(&mut f);
        let r = validate_with_features(&decode(&bytes).unwrap(), &f);
        (r, last_failure_site().offset, at)
    }

    /// Review I1 (2026-11-23): `call_indirect`'s table index without reference-types must be the
    /// single byte `0x00`; a refusal points AT that byte with wasmtime's words, not at the opcode.
    #[test]
    fn call_indirect_table_byte_refusals_point_at_the_byte() {
        let no_refs = |f: &mut Features| f.reference_types = false;
        // i32.const 0 ; call_indirect type 0, table index `80 00` (overlong) — the byte is code[4].
        let (r, off, at) = refusal(&[0x41, 0x00, 0x11, 0x00, 0x80, 0x00], true, no_refs);
        assert_eq!(r, Err(ValidateError::ZeroByteExpected));
        assert_eq!(off, Some(at + 4), "at the table index byte, as wasmtime reports");
        // …and a one-byte nonzero table index, the same rule.
        let (r, off, at) = refusal(&[0x41, 0x00, 0x11, 0x00, 0x01], true, no_refs);
        assert_eq!(r, Err(ValidateError::ZeroByteExpected));
        assert_eq!(off, Some(at + 4));
        // `return_call_indirect` reads its table index as a plain LEB: overlong is valid there.
        let (r, _, _) = refusal(&[0x41, 0x00, 0x13, 0x00, 0x80, 0x00], true, no_refs);
        assert_eq!(r, Ok(()), "return_call_indirect's overlong index is valid (wasm-tools agrees)");
        // With reference-types the overlong form is a valid LEB index.
        let (r, _, _) = refusal(&[0x41, 0x00, 0x11, 0x00, 0x80, 0x00], true, |_| {});
        assert_eq!(r, Ok(()));
    }

    /// Review I1, siblings A and B: without multi-memory, `memory.size` / `memory.grow`'s index is the
    /// single byte `0x00` (an overlong `80 00` was ACCEPTED), and a memarg may not carry the
    /// memory-index flag (it was ACCEPTED). Each refusal points at its byte, in wasmtime's words.
    #[test]
    fn memory_index_byte_refusals_point_at_the_byte() {
        let no_mm = |f: &mut Features| f.multi_memory = false;
        for (code, byte) in [
            (&[0x3f, 0x01, 0x1a][..], 1), // memory.size 1 ; drop
            (&[0x3f, 0x80, 0x00, 0x1a][..], 1), // memory.size `80 00` (overlong 0) ; drop
            (&[0x41, 0x00, 0x40, 0x01, 0x1a][..], 3), // i32.const 0 ; memory.grow 1 ; drop
        ] {
            let (r, off, at) = refusal(code, false, no_mm);
            assert_eq!(r, Err(ValidateError::ZeroByteExpected), "{code:02x?}");
            assert_eq!(off, Some(at + byte), "{code:02x?}: at the memory index byte");
        }
        // i32.const 0 ; i32.load flags `0x42` (align 2 + the memory-index bit), memory 0, offset 0.
        let (r, off, at) = refusal(&[0x41, 0x00, 0x28, 0x42, 0x00, 0x00, 0x1a], false, no_mm);
        assert_eq!(r, Err(ValidateError::MemopReservedFlags));
        assert_eq!(off, Some(at + 3), "at the memarg's flags byte");
        // The plain forms stay valid without multi-memory, and the flagged ones with it.
        assert_eq!(refusal(&[0x3f, 0x00, 0x1a], false, no_mm).0, Ok(()));
        assert_eq!(refusal(&[0x41, 0x00, 0x28, 0x02, 0x00, 0x1a], false, no_mm).0, Ok(()));
        assert_eq!(refusal(&[0x3f, 0x80, 0x00, 0x1a], false, |_| {}).0, Ok(()));
        assert_eq!(refusal(&[0x41, 0x00, 0x28, 0x42, 0x00, 0x00, 0x1a], false, |_| {}).0, Ok(()));
    }

    fn m(rest: &[u8]) -> Vec<u8> {
        let mut v = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        v.extend_from_slice(rest);
        v
    }

    /// The validator and the interpreter must agree on what a constant expression is. When
    /// they disagree the engine is not unsafe — validation runs first — but a *valid* module
    /// gets refused, which is the harder bug to notice. `v128.const` was exactly that from
    /// v0.6.5 (when the interpreter learned it) until 2026-08-05.
    #[test]
    fn a_v128_global_initializer_is_a_constant_expression() {
        // globals: one v128 global initialized to v128.const 0…0.
        let mut sec = vec![0x01, 0x7b, 0x00, 0xfd, 0x0c];
        sec.extend_from_slice(&[0u8; 16]);
        sec.push(0x0b);
        let mut bytes = vec![0x06, u8::try_from(sec.len()).unwrap()];
        bytes.extend_from_slice(&sec);
        let md = decode(&m(&bytes)).expect("decode");
        assert!(
            validate(&md).is_ok(),
            "a v128 global must validate — the interpreter already evaluates it"
        );
    }

    /// The 0xfd prefix carries ~230 opcodes and only `v128.const` is constant; the rest must
    /// still be refused, or the check above would have opened the door to all of them.
    #[test]
    fn a_non_const_simd_op_is_still_not_a_constant_expression() {
        // v128.not (0xfd 0x4d) in a global initializer.
        let sec = vec![0x01, 0x7b, 0x00, 0xfd, 0x4d, 0x0b];
        let mut bytes = vec![0x06, u8::try_from(sec.len()).unwrap()];
        bytes.extend_from_slice(&sec);
        let Ok(md) = decode(&m(&bytes)) else { return };
        assert!(validate(&md).is_err(), "only v128.const is constant");
    }

    #[test]
    fn validates_well_typed_add() {
        // Export (7) before code (10), the order §5.5.2 fixes — this fixture had them reversed
        // until the decoder started enforcing it.
        let bytes = m(&[
            0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
            0x03, 0x02, 0x01, 0x00,
            0x07, 0x07, 0x01, 0x03, b'a', b'd', b'd', 0x00, 0x00,
            0x0a, 0x0b, 0x01, 0x09, 0x01, 0x01, 0x7f, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn rejects_stack_underflow() {
        // type ()->() ; one func ; body: i32.add end
        let bytes = m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x0a, 0x05, 0x01, 0x03, 0x00, 0x6a, 0x0b,
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::StackUnderflow));
    }

    #[test]
    fn rejects_result_type_mismatch() {
        // type ()->(i32) ; body: f32.const 0 end
        let bytes = m(&[
            0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
            0x03, 0x02, 0x01, 0x00,
            0x0a, 0x09, 0x01, 0x07, 0x00, 0x43, 0x00, 0x00, 0x00, 0x00, 0x0b,
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::TypeMismatch));
    }

    // --- GC constant expressions, §3.3.11 (T9a#5, 2026-08-08) ---

    /// The six GC forms that are constant. Validator and interpreter accept exactly the same set, so
    /// they cannot disagree about what a constant expression is — the failure mode a previous defect
    /// had (`v128.const` evaluated fine but validated as invalid, a false rejection).
    #[test]
    fn the_gc_constant_forms_are_accepted_in_a_global_initializer() {
        for src in [
            r#"(module (type $s (struct (field f32)))
                (global (ref $s) (struct.new $s (f32.const 1))))"#,
            r#"(module (type $s (struct (field f32)))
                (global (ref $s) (struct.new_default $s)))"#,
            r#"(module (type $v (array f32))
                (global (ref $v) (array.new $v (f32.const 1) (i32.const 3))))"#,
            r#"(module (type $v (array f32))
                (global (ref $v) (array.new_default $v (i32.const 3))))"#,
            r#"(module (type $v (array f32))
                (global (ref $v) (array.new_fixed $v 2 (f32.const 1) (f32.const 2))))"#,
            r#"(module (global (ref i31) (ref.i31 (i32.const 2))))"#,
        ] {
            assert_eq!(v(src), Ok(()), "should be a valid constant expression: {src}");
        }
    }

    /// …and the typing is real, not a rubber stamp: operand types, arity and the *result* type are all
    /// checked, and a non-constant `0xFB` form is still refused.
    #[test]
    fn gc_constant_expressions_are_still_type_checked() {
        // Wrong field type.
        assert!(matches!(
            v(r#"(module (type $s (struct (field f32)))
                 (global (ref $s) (struct.new $s (i64.const 1))))"#),
            Err(ValidateError::TypeMismatch)
        ));
        // `array.new` wants an i32 length.
        assert!(matches!(
            v(r#"(module (type $v (array f32))
                 (global (ref $v) (array.new $v (f32.const 1) (f32.const 3))))"#),
            Err(ValidateError::TypeMismatch)
        ));
        // `ref.i31` wants an i32.
        assert!(matches!(
            v(r#"(module (global (ref i31) (ref.i31 (f32.const 2))))"#),
            Err(ValidateError::TypeMismatch)
        ));
        // A GC op that is NOT constant stays refused — the set is enumerated, not opened up.
        assert!(matches!(
            v(r#"(module (type $s (struct (field f32)))
                 (global f32 (struct.get $s 0 (ref.null $s))))"#),
            Err(ValidateError::ConstantExpressionRequired | ValidateError::TypeMismatch)
        ));
    }

    /// The interpreter must actually *produce* the value, not merely permit it — a validator that
    /// accepts what the evaluator rejects is the same disagreement in the other direction.
    #[test]
    fn gc_constant_expressions_evaluate_at_instantiation() {
        let src = r#"(module
            (type $s (struct (field i32) (field i32)))
            (type $v (array i32))
            (global $g (ref $s) (struct.new $s (i32.const 7) (i32.const 9)))
            (global $a (ref $v) (array.new $v (i32.const 5) (i32.const 3)))
            (global $i (ref i31) (ref.i31 (i32.const 42)))
            (func (export "field") (result i32) (struct.get $s 1 (global.get $g)))
            (func (export "len") (result i32) (array.len (global.get $a)))
            (func (export "elem") (result i32) (array.get $v (global.get $a) (i32.const 2)))
            (func (export "i31") (result i32) (i31.get_s (global.get $i))))"#;
        let md = decode(&crate::wat::assemble(src.as_bytes()).unwrap()).unwrap();
        assert_eq!(validate(&md), Ok(()));
        let mut inst = crate::interp::Instance::new(md).expect("instantiate");
        for (name, want) in [("field", 9), ("len", 3), ("elem", 5), ("i31", 42)] {
            assert_eq!(
                crate::interp::as_i32(inst.invoke(name, &[]).unwrap()[0]),
                want,
                "{name}"
            );
        }
    }

    // --- declared subtyping, §3.4.5 (2026-08-08) ---

    /// Assemble, decode and validate `src`, returning the verdict.
    ///
    /// The decoder refuses a declared supertype at the type's rec group, in wasm-tools' words
    /// (`DecodeError::BadSubtype`); the rule is the one these tests pin (`super_fault` /
    /// `descriptor_fault`), so that refusal reads here as the validator's `SubType`. The validator's
    /// own copy of the check, for a `Module` nobody decoded, is pinned by
    /// `a_hand_built_module_is_held_to_the_same_subtype_rules`.
    fn v(src: &str) -> ValidateResult<()> {
        let bytes = crate::wat::assemble(src.as_bytes()).expect("assemble");
        match decode(&bytes) {
            Ok(m) => validate(&m),
            Err(DecodeError::BadSubtype(_)) => Err(ValidateError::SubType),
            Err(e) => panic!("decode: {e:?}"),
        }
    }

    /// A `Module`'s fields are public, so `validate` may be handed one the decoder never saw: it
    /// still refuses a final supertype, a mismatch and a dropped descriptor link.
    #[test]
    fn a_hand_built_module_is_held_to_the_same_subtype_rules() {
        let open = |src: &str| decode(&crate::wat::assemble(src.as_bytes()).expect("assemble")).expect("decode");
        let base = open("(module (type $t (sub (struct (field i32)))) (type $s (sub $t (struct (field i32)))))");
        validate(&base).expect("the hierarchy as decoded is valid");
        let mut m = base.clone();
        m.type_finals[0] = true;
        assert_eq!(validate(&m), Err(ValidateError::SubType), "a final supertype");
        let mut m = base.clone();
        m.comp_types[1] = CompType::Struct(Vec::new());
        assert_eq!(validate(&m), Err(ValidateError::SubType), "a subtype that drops a field");
        let d = open(
            "(module (rec (type $a (sub (descriptor $ad) (struct))) (type $ad (sub (describes $a) (struct)))
               (type $b (sub $a (descriptor $bd) (struct))) (type $bd (sub $ad (describes $b) (struct)))))",
        );
        validate(&d).expect("a described hierarchy");
        let mut m = d.clone();
        m.type_links[2].descriptor = None;
        m.type_links[3].describes = None;
        assert_eq!(validate(&m), Err(ValidateError::SubType), "a subtype that drops its descriptor");
        // the clause rules (review of W13, B2), through the same functions as the decoder's
        let mut m = d.clone();
        m.type_links[1].describes = None;
        assert_eq!(validate(&m), Err(ValidateError::InvalidDescriptor), "a descriptor that does not describe back");
        let mut m = d.clone();
        m.type_links[0].descriptor = None;
        assert_eq!(validate(&m), Err(ValidateError::InvalidDescriptor), "a described type without that descriptor");
        let mut m = d.clone();
        m.comp_types[1] = CompType::Array(crate::module::FieldType { storage: StorageType::Val(V::I32), mutable: false });
        assert_eq!(validate(&m), Err(ValidateError::InvalidDescriptor), "a describes clause on an array");
        // the decode limits that bound what follows decoding (review note, 2026-12-02)
        let chain = |n: usize| {
            let types: String = (0..n)
                .map(|i| if i == 0 { "(type (sub (struct)))".into() } else { format!("(type (sub {} (struct)))", i - 1) })
                .collect();
            open(&format!("(module {types})"))
        };
        let mut m = chain(64);
        validate(&m).expect("63 deep, as decoded");
        m.supertypes.push(Some(63));
        m.comp_types.push(CompType::Struct(Vec::new()));
        m.type_finals.push(false);
        m.type_links.push(Default::default());
        assert_eq!(validate(&m), Err(ValidateError::Decode(DecodeError::SubtypeTooDeep { depth: 64 })), "64 deep, hand-built");
        let mut m = chain(2);
        m.supertypes[0] = Some(1);
        assert_eq!(validate(&m), Err(ValidateError::Decode(DecodeError::SupertypeNotBefore)), "a supertype after its subtype");
        let mut m = open("(module (memory 0))");
        let mem = m.memories[0];
        m.memories.resize(101, mem);
        assert_eq!(validate(&m), Err(ValidateError::Decode(DecodeError::LimitExceeded { what: "memories", limit: 100 })), "101 memories");
        m.memories.truncate(100);
        validate(&m).expect("100 memories");
    }

    /// **Finality.** A type is final unless declared `(sub …)`, and a final type cannot be extended.
    /// Nothing enforced this, so any type could be named as any other's supertype.
    #[test]
    fn a_final_type_cannot_be_a_supertype() {
        // Bare `(func)` / `(struct)` are shorthand for `sub final ϵ`.
        assert_eq!(
            v("(module (type $t (func)) (type $s (sub $t (func))))"),
            Err(ValidateError::SubType)
        );
        assert_eq!(
            v("(module (type $t (struct)) (type $s (sub $t (struct))))"),
            Err(ValidateError::SubType)
        );
        // Explicit `sub final`.
        assert_eq!(
            v("(module (type $t (sub final (func))) (type $s (sub $t (func))))"),
            Err(ValidateError::SubType)
        );
        // A type may be open, extended, and the extension made final — after which it closes.
        assert_eq!(
            v("(module (type $t (sub (func))) (type $s (sub final $t (func)))
                 (type $u (sub $s (func))))"),
            Err(ValidateError::SubType)
        );
        // And the same hierarchy without the `final` is valid — so the check is not simply refusing
        // every declared supertype.
        assert_eq!(
            v("(module (type $t (sub (func))) (type $s (sub $t (func)))
                 (type $u (sub $s (func))))"),
            Ok(())
        );
    }

    /// **The assembler was making open types final.** `(sub …)` with no supertype emitted a *bare*
    /// composite type, which is the shorthand for `sub final ϵ` — so the module it produced was not
    /// the module the text described, and a valid hierarchy became invalid. Caught only because the
    /// finality check above started reading the flag.
    #[test]
    fn sub_with_no_supertype_assembles_as_open_not_final() {
        assert_eq!(
            v("(module (type $b (sub (struct))) (type $d (sub $b (struct))))"),
            Ok(())
        );
        // The distinction is real in the bytes: `(struct)` alone is final and refuses the extension.
        assert_eq!(
            v("(module (type $b (struct)) (type $d (sub $b (struct))))"),
            Err(ValidateError::SubType)
        );
    }

    #[test]
    fn a_declared_supertype_of_a_different_kind_is_refused() {
        for src in [
            "(module (type $a (sub (array i32))) (type $s (sub $a (struct))))",
            "(module (type $s (sub (struct))) (type $a (sub $s (array i32))))",
            "(module (type $f (sub (func (param i32) (result i32)))) (type $s (sub $f (struct))))",
        ] {
            assert_eq!(v(src), Err(ValidateError::SubType), "should refuse: {src}");
        }
    }

    /// Struct extension appends; it never drops, reorders, or changes a field's mutability.
    #[test]
    fn struct_subtyping_may_only_append_matching_fields() {
        // Appending is fine, and a shared immutable field may narrow (covariant).
        assert_eq!(
            v("(module (type $b (sub (struct (field i32))))
                 (type $d (sub $b (struct (field i32) (field i64)))))"),
            Ok(())
        );
        // Dropping a field is not.
        assert_eq!(
            v("(module (type $b (sub (struct (field i32) (field i64))))
                 (type $d (sub $b (struct (field i32)))))"),
            Err(ValidateError::SubType)
        );
        // A shared field's type must still match.
        assert_eq!(
            v("(module (type $b (sub (struct (field i32))))
                 (type $d (sub $b (struct (field i64)))))"),
            Err(ValidateError::SubType)
        );
        // Mutability is part of the field type, in both directions.
        assert_eq!(
            v("(module (type $b (sub (struct (field i32))))
                 (type $d (sub $b (struct (field (mut i32))))))"),
            Err(ValidateError::SubType)
        );
        assert_eq!(
            v("(module (type $b (sub (struct (field (mut i32)))))
                 (type $d (sub $b (struct (field i32)))))"),
            Err(ValidateError::SubType)
        );
        // A packed field matches only the identical packing.
        assert_eq!(
            v("(module (type $b (sub (struct (field i8))))
                 (type $d (sub $b (struct (field i16)))))"),
            Err(ValidateError::SubType)
        );
        assert_eq!(
            v("(module (type $b (sub (struct (field i8)))) (type $d (sub $b (struct (field i8)))))"),
            Ok(())
        );
    }

    /// Function subtyping: **parameters contravariant, results covariant**. Getting a direction
    /// backwards is silent — it would accept a hierarchy that lets `call_ref` pass the wrong type —
    /// so both directions are asserted, not just the accepting one.
    #[test]
    fn func_subtyping_is_contravariant_in_params_and_covariant_in_results() {
        // `$s <: $t` requires $t's param to be a subtype of $s's (accept more), and $s's result to
        // be a subtype of $t's (promise more).
        assert_eq!(
            v("(module (type $x (sub (struct))) (type $y (sub $x (struct)))
                 (type $t (sub (func (param (ref $y)) (result anyref))))
                 (type $s (sub $t (func (param (ref $x)) (result (ref any))))))"),
            Ok(())
        );
        // Narrowing a parameter is the wrong direction.
        assert_eq!(
            v("(module (type $x (sub (struct))) (type $y (sub $x (struct)))
                 (type $t (sub (func (param (ref $x)))))
                 (type $s (sub $t (func (param (ref $y))))))"),
            Err(ValidateError::SubType)
        );
        // Arity must match on both sides.
        assert_eq!(
            v("(module (type $t (sub (func (param i32)))) (type $s (sub $t (func))))"),
            Err(ValidateError::SubType)
        );
        assert_eq!(
            v("(module (type $t (sub (func (result i32)))) (type $s (sub $t (func))))"),
            Err(ValidateError::SubType)
        );
    }

    /// Two structurally identical rec groups are **one type** (§3.1.4), so `$f1` and `$f2` here are
    /// the same type and the extension is valid.
    ///
    /// This used to be pinned as a *limitation* — the check could not tell the pair apart, so it
    /// accepted rather than refused. Canonicalisation decides it properly, and the approximation
    /// that stood in for it is gone.
    #[test]
    fn structurally_equal_rec_groups_are_the_same_type() {
        assert_eq!(
            v("(module
                 (rec (type $f1 (sub (func))) (type $s1 (sub (struct (field (ref $f1))))))
                 (rec (type $f2 (sub (func))) (type $s2 (sub (struct (field (ref $f2))))))
                 (type (sub $s2 (struct (field (ref $f1))))))"),
            Ok(())
        );
    }

    /// The other direction, which is the one that makes canonicalisation a *check* and not a
    /// rubber stamp: a rec group whose member refers to **its own** member is a different type from
    /// one referring **outward** to an identically-shaped type, even though the two spell out the
    /// same bytes locally. `type-rec.wast` asserts this and wasmrt used to get it wrong in both
    /// directions — accepting the invalid module, because it compared indices.
    #[test]
    fn a_self_referential_rec_group_differs_from_one_referring_outward() {
        // Group B's struct points at group A's `$f1`, not at its own `$f2`, so `$f2` is NOT `$f1`
        // and a `(ref $f1)` global cannot hold a `$f2` function.
        assert_eq!(
            v("(module
                 (rec (type $f1 (func)) (type (struct (field (ref $f1)))))
                 (rec (type $f2 (func)) (type (struct (field (ref $f1)))))
                 (func $f (type $f2))
                 (global (ref $f1) (ref.func $f)))"),
            Err(ValidateError::TypeMismatch)
        );
        // Written self-referentially in both groups, they ARE the same type and it is valid.
        assert_eq!(
            v("(module
                 (rec (type $f1 (func)) (type (struct (field (ref $f1)))))
                 (rec (type $f2 (func)) (type (struct (field (ref $f2)))))
                 (func $f (type $f2))
                 (global (ref $f1) (ref.func $f)))"),
            Ok(())
        );
    }

    /// `call_indirect`'s runtime check is **type identity with subtyping**, not signature shape — the
    /// third site to need that. Both functions here are `(func)`, so a param/result comparison lets the
    /// call through; the types differ because rec-group membership differs, so it must trap.
    #[test]
    fn call_indirect_traps_on_a_same_shaped_but_different_type() {
        let src = r#"(module
            (rec (type $a1 (sub (func))) (type $a2 (sub $a1 (func))))
            (rec (type $b1 (sub (func))) (type $b2 (sub $a1 (func))))
            (func $f (type $b1))
            (table 1 funcref) (elem (i32.const 0) $f)
            (func (export "go") (call_indirect (type $a1) (i32.const 0))))"#;
        let bytes = crate::wat::assemble(src.as_bytes()).expect("assemble");
        let md = decode(&bytes).expect("decode");
        assert_eq!(validate(&md), Ok(()), "the module itself is valid");
        let mut inst = crate::interp::Instance::new(md).expect("instantiate");
        assert_eq!(
            inst.invoke("go", &[]).err(),
            Some(crate::interp::Trap::IndirectTypeMismatch),
            "$b1 and $a1 are both (func) but are different types"
        );
    }

    /// The other direction: a callee whose type is a **subtype** of the declared one must be allowed
    /// through (§4.4.8), which equality refused.
    #[test]
    fn call_indirect_accepts_a_subtype_of_the_declared_type() {
        let src = r#"(module
            (type $t0 (sub (func)))
            (type $t1 (sub $t0 (func)))
            (func $f (type $t1))
            (table 1 funcref) (elem (i32.const 0) $f)
            (func (export "go") (call_indirect (type $t0) (i32.const 0))))"#;
        let bytes = crate::wat::assemble(src.as_bytes()).expect("assemble");
        let md = decode(&bytes).expect("decode");
        let mut inst = crate::interp::Instance::new(md).expect("instantiate");
        assert!(inst.invoke("go", &[]).is_ok(), "$t1 <: $t0, so the call is legal");
    }

    /// A rec group is the unit of identity, so **group size is part of the type**: a two-member group
    /// of `(func)`s is not the same type as a standalone `(func)`. The assembler was flattening every
    /// `(rec …)` into singletons, which silently changed what its output meant.
    #[test]
    fn rec_group_membership_is_part_of_type_identity() {
        let two = crate::wat::assemble(
            b"(module (rec (type $a (func)) (type $b (func))) (type $c (func)))",
        )
        .expect("assemble");
        let md = decode(&two).expect("decode");
        // $a and $b are members of one group of two; $c is its own singleton. None are equal.
        assert!(!md.types_equal(0, 2), "a two-member group is not a singleton");
        assert!(!md.types_equal(0, 1), "distinct positions in a group are distinct types");
        // The emitted binary must actually contain the rec wrapper (0x4e), or none of the above is
        // being tested — it was absent before, which is how the flattening went unnoticed.
        assert!(two.contains(&0x4e), "the type section must carry the rec group");
    }

    #[test]
    fn rejects_function_code_count_mismatch() {
        // The decoder now refuses this at the right stage (§5.5.13 is malformed, not invalid), so
        // it can no longer be reached through `decode` — pinned there by
        // `module::tests::rejects_function_code_count_mismatch_at_decode`.
        //
        // The validator's arm stays and is exercised by building the mismatch directly, because
        // `Module`'s fields are public: `validate` can be handed a module nobody decoded. A check
        // that is only harmless "because that case cannot occur" becomes a bug the moment it can —
        // the third-order lesson from T8.
        let bytes = m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b,
        ]);
        let mut md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Ok(()));
        md.code.clear();
        assert_eq!(validate(&md), Err(ValidateError::CountMismatch));
    }

    #[test]
    fn resource_cap_rejects_huge_locals() {
        // (func) with one locals run of count 0xFFFFFFFF: the DECODER refuses it now (I11, wasmtime's
        // limit), so the validator's cap is checked on a decoded module whose count is then raised.
        let bytes = m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x0a, 0x0a, 0x01, 0x08, 0x01, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x7f, 0x0b,
        ]);
        assert_eq!(decode(&bytes), Err(crate::types::DecodeError::TooManyLocals));
        let mut md = decode(&m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x0a, 0x06, 0x01, 0x04, 0x01, 0x01, 0x7f, 0x0b,
        ]))
        .unwrap();
        md.code[0].locals[0].count = u32::MAX;
        assert_eq!(validate(&md), Err(ValidateError::TooManyLocals));
    }

    #[test]
    fn resource_cap_rejects_deep_nesting() {
        let depth = MAX_CTRL_DEPTH + 1;
        let mut body = vec![0x00u8]; // no locals
        for _ in 0..depth {
            body.extend_from_slice(&[0x02, 0x40]); // block (empty type)
        }
        body.resize(body.len() + depth, 0x0b); // matching `end`s
        body.push(0x0b); // function end
        let mut code = vec![0x01u8]; // one body
        write_uleb(&mut code, body.len() as u32);
        code.extend_from_slice(&body);
        let mut section = vec![0x0au8];
        write_uleb(&mut section, code.len() as u32);
        section.extend_from_slice(&code);
        let mut rest = vec![0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00];
        rest.extend_from_slice(&section);
        let md = decode(&m(&rest)).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::NestingTooDeep));
    }

    #[test]
    fn memory_ops_require_a_memory() {
        // (func (result i32) memory.size) with no memory -> MissingMemory.
        let no_mem = m(&[
            0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
            0x03, 0x02, 0x01, 0x00,
            0x0a, 0x06, 0x01, 0x04, 0x00, 0x3f, 0x00, 0x0b, // memory.size 0 ; end
        ]);
        let md = decode(&no_mem).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::MissingMemory));

        // Same, but with a memory declared -> valid.
        let with_mem = m(&[
            0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
            0x03, 0x02, 0x01, 0x00,
            0x05, 0x03, 0x01, 0x00, 0x01, // memory: count 1, flag 0, min 1
            0x0a, 0x06, 0x01, 0x04, 0x00, 0x3f, 0x00, 0x0b,
        ]);
        let md = decode(&with_mem).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    /// A table type's element type is a REFERENCE type (§3.2.4).
    ///
    /// The decoder refuses a numeric one as malformed, which is the right stage and the one that
    /// matters for a module read off disk (`module.rs`). This is the SECOND stage, and it is not
    /// redundant: [`Module`]'s fields are public, so an embedder — or one of our own tests — can
    /// hand `validate` a table type no decoder ever read. A `v128`-element table type-checks its
    /// way through `table.get`, and the value it hands back is the engine's null sentinel.
    #[test]
    fn a_tables_element_type_must_be_a_reference_type() {
        let mut md = decode(&m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type: [] -> []
            0x04, 0x04, 0x01, 0x70, 0x00, 0x01, // table: funcref, min 1
        ]))
        .expect("the funcref form decodes");
        assert_eq!(validate(&md), Ok(()), "the control must validate");
        for numeric in [V::I32, V::I64, V::F64, V::V128] {
            md.tables[0].element = numeric;
            assert_eq!(
                validate(&md),
                Err(ValidateError::TypeMismatch),
                "a table of {numeric:?} is not a table"
            );
        }
    }

    /// Calls over many imports (W5, 2026-11-25).
    ///
    /// ⚠️ Validating each `call` walked every import and cloned the callee's type — O(imports × calls),
    /// two counts the MODULE chooses. Measured before the fix (release CLI): 20,000 imports and 200,000
    /// calls took **4.9–5.3 s**, against wasm-tools' 0.10 s; after, 0.08 s. The counts here make a return
    /// to the walk impossible to miss (10⁹ steps), with no timing assertion to flake. Inverted: with the
    /// walk put back in `call`, this test took 7.96 s (debug); with the table, 0.03 s.
    #[test]
    fn many_calls_over_many_imports_are_not_quadratic() {
        const IMPORTS: u32 = 10_000;
        const CALLS: usize = 100_000;
        let leb = |mut n: u32, out: &mut Vec<u8>| loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            out.push(if n == 0 { b } else { b | 0x80 });
            if n == 0 {
                break;
            }
        };
        let section = |id: u8, payload: &[u8], out: &mut Vec<u8>| {
            out.push(id);
            leb(payload.len() as u32, out);
            out.extend_from_slice(payload);
        };
        let mut m = alloc::vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        section(0x01, &[0x01, 0x60, 0x00, 0x00], &mut m);
        let mut imports = Vec::new();
        leb(IMPORTS, &mut imports);
        for i in 0..IMPORTS {
            let name = alloc::format!("f{i}");
            imports.extend_from_slice(&[0x01, b'm', name.len() as u8]);
            imports.extend_from_slice(name.as_bytes());
            imports.extend_from_slice(&[0x00, 0x00]); // a function of type 0
        }
        section(0x02, &imports, &mut m);
        section(0x03, &[0x01, 0x00], &mut m);
        // one body: `call <the last import>` CALLS times
        let mut target = Vec::new();
        leb(IMPORTS - 1, &mut target);
        let mut body = alloc::vec![0x00];
        for _ in 0..CALLS {
            body.push(0x10);
            body.extend_from_slice(&target);
        }
        body.push(0x0b);
        let mut code = alloc::vec![0x01];
        leb(body.len() as u32, &mut code);
        code.extend_from_slice(&body);
        section(0x0a, &code, &mut m);

        let md = crate::module::decode_validated(&m, &Features::all()).expect("valid");
        assert_eq!(md.code[0].decode_ir().expect("decodes").len(), CALLS + 1);
        assert_eq!(validate(&md), Ok(()), "the decode-then-validate path too");
    }

    /// Export-name uniqueness over a realistic export count.
    ///
    /// ⚠️ This was a pairwise loop — O(n²) over a number the MODULE chooses. Measured before the
    /// fix: 128,000 exports (a 1.1 MB module) took **11.9 s** to validate, against wasm-tools'
    /// 0.13 s, and the curve doubled four times as `n` doubled twice. That is a denial of service
    /// paid before anything runs. The count here is deliberately large enough that a return to the
    /// pairwise loop is impossible to miss.
    #[test]
    fn many_distinct_exports_are_not_quadratic() {
        const N: u32 = 20_000;
        let mut exports: Vec<u8> = Vec::new();
        for i in 0..N {
            let name = alloc::format!("e{i}");
            exports.push(name.len() as u8);
            exports.extend_from_slice(name.as_bytes());
            exports.extend_from_slice(&[0x00, 0x00]); // kind = func, index 0
        }
        let mut sec: Vec<u8> = Vec::new();
        // The export section's own vector length, as a LEB128 u32.
        let mut n = N;
        loop {
            let b = (n & 0x7f) as u8;
            n >>= 7;
            sec.push(if n == 0 { b } else { b | 0x80 });
            if n == 0 {
                break;
            }
        }
        sec.extend_from_slice(&exports);
        let mut body: Vec<u8> = vec![
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // type
            0x03, 0x02, 0x01, 0x00, // func 0
        ];
        body.push(0x07);
        let mut len = sec.len() as u32;
        loop {
            let b = (len & 0x7f) as u8;
            len >>= 7;
            body.push(if len == 0 { b } else { b | 0x80 });
            if len == 0 {
                break;
            }
        }
        body.extend_from_slice(&sec);
        body.extend_from_slice(&[0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b]); // code
        let md = decode(&m(&body)).expect("decodes");
        assert_eq!(md.exports.len(), N as usize);
        assert_eq!(validate(&md), Ok(()));
        // …and a duplicate anywhere in that many names is still caught: making it fast must not
        // make it blind.
        let mut dup = md.clone();
        dup.exports[N as usize - 1].name = dup.exports[0].name.clone();
        assert_eq!(validate(&dup), Err(ValidateError::DuplicateExport));
    }

    #[test]
    fn rejects_duplicate_export() {
        // two exports both named "a" of the one function -> DuplicateExport.
        let bytes = m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x07, 0x09, 0x02, 0x01, b'a', 0x00, 0x00, 0x01, b'a', 0x00, 0x00,
            0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b,
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::DuplicateExport));
    }

    #[test]
    fn rejects_reserved_alignment() {
        // (func (param i32) i32.load align=4 (>2 natural) drop) -> InvalidAlignment.
        // body: local.get 0 ; i32.load align=4 offset=0 ; drop ; end
        let bytes = m(&[
            0x01, 0x05, 0x01, 0x60, 0x01, 0x7f, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x05, 0x03, 0x01, 0x00, 0x01, // a memory so the op is otherwise valid
            0x0a, 0x0a, 0x01, 0x08, 0x00, 0x20, 0x00, 0x28, 0x04, 0x00, 0x1a, 0x0b,
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::InvalidAlignment));
    }

    // --- memory64 typing ---

    /// Section 5 declaring one memory64 memory (limits flag `0x04` = i64 index), min 1.
    const MEM64: [u8; 5] = [0x05, 0x03, 0x01, 0x04, 0x01];

    #[test]
    fn mem64_address_must_be_i64() {
        // (func) i32.const 0 ; i32.load ; drop  — an i32 address on a 64-bit memory.
        let mut rest = vec![0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00];
        rest.extend_from_slice(&MEM64);
        rest.extend_from_slice(&[
            0x0a, 0x0a, 0x01, 0x08, 0x00, 0x41, 0x00, 0x28, 0x02, 0x00, 0x1a, 0x0b,
        ]);
        let md = decode(&m(&rest)).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::TypeMismatch));

        // Same body with an i64 address (0x42 = i64.const) -> valid.
        let mut ok = vec![0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00];
        ok.extend_from_slice(&MEM64);
        ok.extend_from_slice(&[
            0x0a, 0x0a, 0x01, 0x08, 0x00, 0x42, 0x00, 0x28, 0x02, 0x00, 0x1a, 0x0b,
        ]);
        let md = decode(&m(&ok)).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn mem64_size_yields_i64() {
        // (func (result i32) memory.size) over a 64-bit memory -> the result is i64.
        let mut rest = vec![0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f, 0x03, 0x02, 0x01, 0x00];
        rest.extend_from_slice(&MEM64);
        rest.extend_from_slice(&[0x0a, 0x06, 0x01, 0x04, 0x00, 0x3f, 0x00, 0x0b]);
        let md = decode(&m(&rest)).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::TypeMismatch));

        // Declaring the result as i64 (0x7e) -> valid.
        let mut ok = vec![0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7e, 0x03, 0x02, 0x01, 0x00];
        ok.extend_from_slice(&MEM64);
        ok.extend_from_slice(&[0x0a, 0x06, 0x01, 0x04, 0x00, 0x3f, 0x00, 0x0b]);
        let md = decode(&m(&ok)).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn rejects_memarg_offset_above_u32_on_32bit_memory() {
        // i32.load offset=2^32 against a 32-bit memory -> InvalidMemArgOffset.
        let body = [
            0x00, 0x41, 0x00, 0x28, 0x02, 0x80, 0x80, 0x80, 0x80, 0x10, 0x1a, 0x0b,
        ];
        let bytes = m(&[
            0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
            0x03, 0x02, 0x01, 0x00,
            0x05, 0x03, 0x01, 0x00, 0x01, // 32-bit memory, min 1
            0x0a, 0x0e, 0x01, 0x0c, body[0], body[1], body[2], body[3], body[4], body[5],
            body[6], body[7], body[8], body[9], body[10], body[11],
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::InvalidMemArgOffset));

        // The same offset on a 64-bit memory is legal (bounds are a runtime concern).
        let mut body64 = body;
        body64[1] = 0x42; // i64.const address
        let mut ok = vec![0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00];
        ok.extend_from_slice(&MEM64);
        ok.extend_from_slice(&[0x0a, 0x0e, 0x01, 0x0c]);
        ok.extend_from_slice(&body64);
        let md = decode(&m(&ok)).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn mem64_data_offset_must_be_i64() {
        // An active data segment on a 64-bit memory needs an i64 offset const-expr.
        let mut rest = MEM64.to_vec();
        // data: 1 segment, flag 0 (active, memory 0), (i32.const 0), 1 byte
        rest.extend_from_slice(&[0x0b, 0x07, 0x01, 0x00, 0x41, 0x00, 0x0b, 0x01, 0x2a]);
        let md = decode(&m(&rest)).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::TypeMismatch));

        // i64.const (0x42) -> valid.
        let mut ok = MEM64.to_vec();
        ok.extend_from_slice(&[0x0b, 0x07, 0x01, 0x00, 0x42, 0x00, 0x0b, 0x01, 0x2a]);
        let md = decode(&m(&ok)).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn rejects_memory64_limits_above_the_type_ceiling() {
        // min = 2^48 + 1 pages exceeds the 64-bit memory ceiling (2^48).
        let bytes = m(&[
            0x05, 0x09, 0x01, 0x04, 0x81, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40,
        ]);
        let md = decode(&bytes).unwrap();
        assert_eq!(validate(&md), Err(ValidateError::InvalidLimits));

        // Exactly 2^48 is at the ceiling -> accepted.
        let ok = m(&[
            0x05, 0x09, 0x01, 0x04, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40,
        ]);
        let md = decode(&ok).unwrap();
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn accepts_64bit_table_but_still_refuses_a_shared_one() {
        // 🔻 **REWRITTEN, NOT DELETED (T13, 2026-08-19).** This test used to assert the
        // opposite — *"tables are 32-bit-indexed; an i64 table type is malformed"* — which was
        // true while table64 was out of scope. **A test that asserts a REFUSAL is a test of a
        // DECISION, and it expires with the decision**; the owner brought table64 into scope,
        // so the assertion inverts. It is rewritten in place because the *reasoning* in a
        // refusal test is the best summary of what the replacement rule has to cover — here,
        // that exactly one of the two flag bits changed meaning.
        //
        // table section: 1 table, funcref (0x70), limits flag, min 1.
        let table = |flag: u8| m(&[0x04, 0x04, 0x01, 0x70, flag, 0x01]);
        // 0x04 = i64 index — now VALID.
        assert!(decode(&table(0x04)).is_ok(), "a 64-bit table is in scope since T13");
        // 0x02 = shared — still refused: a shared table is shared-everything-threads, which wasmtime parses
        // and wasmrt does not implement. Keeping this beside the change stops "we un-refused the flag byte".
        assert_eq!(
            decode(&table(0x02)),
            Err(crate::types::DecodeError::UnimplementedProposal),
            "a shared table is still refused"
        );
        // 0x06 = shared + i64 — the shared half still decides it.
        assert_eq!(decode(&table(0x06)), Err(crate::types::DecodeError::UnimplementedProposal));
    }

    // --- the previously deferred typing arms: SIMD / atomics / GC / EH ---

    /// Assemble a module from `(section_id, content)` pairs (content < 128 bytes).
    fn asm(sections: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut v = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        for (id, c) in sections {
            v.push(*id);
            v.push(c.len() as u8);
            v.extend_from_slice(c);
        }
        v
    }
    /// A code section holding one body.
    fn code1(body: &[u8]) -> Vec<u8> {
        let mut c = vec![0x01u8, body.len() as u8];
        c.extend_from_slice(body);
        c
    }
    /// `() -> ()` with one memory (min 1) and `body`.
    fn mem_mod(body: &[u8]) -> Vec<u8> {
        asm(&[
            (1, vec![0x01, 0x60, 0x00, 0x00]),
            (3, vec![0x01, 0x00]),
            (5, vec![0x01, 0x00, 0x01]),
            (10, code1(body)),
        ])
    }
    fn check(bytes: &[u8]) -> ValidateResult<()> {
        validate(&decode(bytes).unwrap())
    }

    #[test]
    fn simd_typing_accepts_and_checks_alignment() {
        // i32.const 0 ; v128.load align=4 ; drop  — align 4 (16 bytes) is the natural max.
        let ok = [0x00, 0x41, 0x00, 0xfd, 0x00, 0x04, 0x00, 0x1a, 0x0b];
        assert_eq!(check(&mem_mod(&ok)), Ok(()));

        // align=5 exceeds the natural alignment of v128.load.
        let over = [0x00, 0x41, 0x00, 0xfd, 0x00, 0x05, 0x00, 0x1a, 0x0b];
        assert_eq!(
            check(&mem_mod(&over)),
            Err(ValidateError::InvalidAlignment)
        );

        // A narrower SIMD load has a smaller natural maximum: v128.load8_splat (0x07) is 1
        // byte, so align=1 is already too much.
        let lane_over = [0x00, 0x41, 0x00, 0xfd, 0x07, 0x01, 0x00, 0x1a, 0x0b];
        assert_eq!(
            check(&mem_mod(&lane_over)),
            Err(ValidateError::InvalidAlignment)
        );
    }

    #[test]
    fn simd_memory_op_requires_a_memory() {
        // The same v128.load in a module with NO memory must be rejected, not silently
        // accepted the way an unchecked SIMD arm would.
        let body = [0x00, 0x41, 0x00, 0xfd, 0x00, 0x04, 0x00, 0x1a, 0x0b];
        let no_mem = asm(&[
            (1, vec![0x01, 0x60, 0x00, 0x00]),
            (3, vec![0x01, 0x00]),
            (10, code1(&body)),
        ]);
        assert_eq!(check(&no_mem), Err(ValidateError::MissingMemory));
    }

    #[test]
    fn simd_typing_rejects_a_wrong_operand_type() {
        // i32.const 0 ; i32.add — feeding an i32 where i32x4.add wants two v128s.
        // (i32x4.add = 0xfd 0xae 0x01)
        let bad = [
            0x00, 0x41, 0x00, 0x41, 0x00, 0xfd, 0xae, 0x01, 0x1a, 0x0b,
        ];
        assert_eq!(check(&mem_mod(&bad)), Err(ValidateError::TypeMismatch));
    }

    #[test]
    fn atomic_alignment_must_be_exact() {
        // i32.atomic.load requires align=2 EXACTLY — unlike a scalar load, where a smaller
        // alignment is merely a hint and stays valid.
        let ok = [0x00, 0x41, 0x00, 0xfe, 0x10, 0x02, 0x00, 0x1a, 0x0b];
        assert_eq!(check(&mem_mod(&ok)), Ok(()));

        let under = [0x00, 0x41, 0x00, 0xfe, 0x10, 0x01, 0x00, 0x1a, 0x0b];
        assert_eq!(
            check(&mem_mod(&under)),
            Err(ValidateError::InvalidAlignment)
        );

        // The scalar counterpart with the same under-alignment stays valid.
        let scalar = [0x00, 0x41, 0x00, 0x28, 0x01, 0x00, 0x1a, 0x0b];
        assert_eq!(check(&mem_mod(&scalar)), Ok(()));
    }

    #[test]
    fn atomic_rmw_typing() {
        // i32.atomic.rmw.add : [addr, i32] -> [i32]
        let ok = [
            0x00, 0x41, 0x00, 0x41, 0x05, 0xfe, 0x1e, 0x02, 0x00, 0x1a, 0x0b,
        ];
        assert_eq!(check(&mem_mod(&ok)), Ok(()));

        // …fed an i64 value instead of an i32.
        let bad = [
            0x00, 0x41, 0x00, 0x42, 0x05, 0xfe, 0x1e, 0x02, 0x00, 0x1a, 0x0b,
        ];
        assert_eq!(check(&mem_mod(&bad)), Err(ValidateError::TypeMismatch));
    }

    /// `() -> ()` plus a struct type `$1` whose single i32 field has mutability `mutable`.
    fn struct_mod(body: &[u8], mutable: u8) -> Vec<u8> {
        asm(&[
            (
                1,
                vec![0x02, 0x60, 0x00, 0x00, 0x5f, 0x01, 0x7f, mutable],
            ),
            (3, vec![0x01, 0x00]),
            (10, code1(body)),
        ])
    }

    #[test]
    fn gc_struct_typing() {
        // struct.new_default $1 ; struct.get $1 0 ; drop
        let ok = [
            0x00, 0xfb, 0x01, 0x01, 0xfb, 0x02, 0x01, 0x00, 0x1a, 0x0b,
        ];
        assert_eq!(check(&struct_mod(&ok, 0x01)), Ok(()));

        // Field index 1 on a one-field struct.
        let bad_field = [
            0x00, 0xfb, 0x01, 0x01, 0xfb, 0x02, 0x01, 0x01, 0x1a, 0x0b,
        ];
        assert_eq!(
            check(&struct_mod(&bad_field, 0x01)),
            Err(ValidateError::UndefinedField)
        );
    }

    #[test]
    fn gc_struct_set_requires_a_mutable_field() {
        // struct.new_default $1 ; i32.const 5 ; struct.set $1 0
        let body = [
            0x00, 0xfb, 0x01, 0x01, 0x41, 0x05, 0xfb, 0x05, 0x01, 0x00, 0x0b,
        ];
        assert_eq!(check(&struct_mod(&body, 0x01)), Ok(()));
        assert_eq!(
            check(&struct_mod(&body, 0x00)),
            Err(ValidateError::ImmutableField)
        );
    }

    #[test]
    fn gc_packed_field_needs_a_sign_aware_get() {
        // A packed i8 field (storage 0x78) must be read with struct.get_s/_u, not struct.get.
        let plain = [
            0x00, 0xfb, 0x01, 0x01, 0xfb, 0x02, 0x01, 0x00, 0x1a, 0x0b,
        ];
        let packed = asm(&[
            (
                1,
                vec![0x02, 0x60, 0x00, 0x00, 0x5f, 0x01, 0x78, 0x01],
            ),
            (3, vec![0x01, 0x00]),
            (10, code1(&plain)),
        ]);
        assert_eq!(check(&packed), Err(ValidateError::TypeMismatch));

        // struct.get_s (0x03) on the same field is well-typed.
        let signed = [
            0x00, 0xfb, 0x01, 0x01, 0xfb, 0x03, 0x01, 0x00, 0x1a, 0x0b,
        ];
        let ok = asm(&[
            (
                1,
                vec![0x02, 0x60, 0x00, 0x00, 0x5f, 0x01, 0x78, 0x01],
            ),
            (3, vec![0x01, 0x00]),
            (10, code1(&signed)),
        ]);
        assert_eq!(check(&ok), Ok(()));
    }

    /// `() -> results` plus a tag of type `(i32) -> ()`.
    fn eh_mod(body: &[u8], results: &[u8]) -> Vec<u8> {
        let mut ty = vec![0x02u8, 0x60, 0x00];
        ty.push(results.len() as u8);
        ty.extend_from_slice(results);
        ty.extend_from_slice(&[0x60, 0x01, 0x7f, 0x00]);
        asm(&[
            (1, ty),
            (3, vec![0x01, 0x00]),
            (13, vec![0x01, 0x00, 0x01]),
            (10, code1(body)),
        ])
    }

    #[test]
    fn eh_try_table_typing() {
        // (block (result i32) (try_table (catch $e 0) (i32.const 42) (throw $e)))
        // ⚠️ The catch label counts from OUTSIDE the try_table, so the enclosing block is 0.
        let ok = [
            0x00, 0x02, 0x7f, 0x1f, 0x7f, 0x01, 0x00, 0x00, 0x00, 0x41, 0x2a, 0x08, 0x00, 0x0b,
            0x0b, 0x0b,
        ];
        assert_eq!(check(&eh_mod(&ok, &[0x7f])), Ok(()));

        // A `catch_all` clause binds nothing, so its target label must carry no values —
        // here it targets a `(result i32)` block.
        let bad_all = [
            0x00, 0x02, 0x7f, 0x1f, 0x7f, 0x01, 0x02, 0x00, 0x41, 0x2a, 0x08, 0x00, 0x0b, 0x0b,
            0x0b,
        ];
        assert_eq!(
            check(&eh_mod(&bad_all, &[0x7f])),
            Err(ValidateError::TypeMismatch)
        );
    }

    #[test]
    fn eh_throw_checks_the_tag() {
        // throw $e with no i32 on the stack.
        let underflow = [0x00, 0x08, 0x00, 0x0b];
        assert_eq!(
            check(&eh_mod(&underflow, &[])),
            Err(ValidateError::StackUnderflow)
        );

        // A tag index out of range.
        let bad_tag = [0x00, 0x41, 0x00, 0x08, 0x09, 0x0b];
        assert_eq!(
            check(&eh_mod(&bad_tag, &[])),
            Err(ValidateError::UndefinedTag)
        );
    }

    #[test]
    fn eh_legacy_try_catch_typing() {
        // (try (result i32) (i32.const 3) (throw $e) (catch $e))
        let ok = [
            0x00, 0x06, 0x7f, 0x41, 0x03, 0x08, 0x00, 0x07, 0x00, 0x0b, 0x0b,
        ];
        assert_eq!(check(&eh_mod(&ok, &[0x7f])), Ok(()));

        // A bare `catch` whose enclosing opener is a plain block, not a `try`: refused while DECODING, as
        // wasmtime refuses it while parsing ("`catch` found outside `LegacyTry` block"; I13, 2026-11-24).
        let bare = [0x00, 0x02, 0x40, 0x07, 0x00, 0x0b, 0x0b];
        assert_eq!(
            decode(&eh_mod(&bare, &[])),
            Err(crate::types::DecodeError::OutsideBlock { found: "catch", frame: "LegacyTry" })
        );
    }

    /// `delegate l` terminates its `try` and names a label OUTSIDE it.
    ///
    /// ⚠️ This asserted `UnsupportedValidation` — refused outright "matching the frozen oracle",
    /// which retired on 2026-08-11. A construct refused because another engine refused it is a
    /// deliberate deviation, and T13 has none.
    #[test]
    fn eh_delegate_validates_and_names_an_outer_label() {
        // (block (try (i32.const 4) (throw $e) (delegate 0)))
        let body = [
            0x00, 0x02, 0x40, 0x06, 0x40, 0x41, 0x04, 0x08, 0x00, 0x18, 0x00, 0x0b, 0x0b,
        ];
        assert_eq!(check(&eh_mod(&body, &[])), Ok(()));

        // …and the label must resolve. `delegate` has already closed its own try, so with only
        // the block and the function label left, 2 names nothing.
        let bad = [
            0x00, 0x02, 0x40, 0x06, 0x40, 0x41, 0x04, 0x08, 0x00, 0x18, 0x09, 0x0b, 0x0b,
        ];
        assert_eq!(
            check(&eh_mod(&bad, &[])),
            Err(ValidateError::UnknownLabel)
        );

        // `delegate` only closes a `try`; standing where a `block`'s `end` belongs is malformed.
        // One `end` only: `delegate` closes the block in place of it, so the function's own
        // `end` is the last byte.
        let not_a_try = [0x00, 0x02, 0x40, 0x18, 0x00, 0x0b];
        assert_eq!(
            decode(&eh_mod(&not_a_try, &[])),
            Err(crate::types::DecodeError::OutsideBlock { found: "delegate", frame: "LegacyTry" })
        );
    }

    // ---- Proposal gating (T8) -------------------------------------------------------
    //
    // One vector per gateable proposal, each a module whose ONLY post-1.0 construct is
    // that proposal. Each is checked twice: it must validate with `Features::all()` (so
    // the vector is genuinely a valid module and the gate is what rejected it), and it
    // must be refused **naming that exact proposal** with only that one flag cleared.
    //
    // A vector that failed for some unrelated reason would pass a one-sided
    // "assert it errors" test while proving nothing — hence the positive half.

    /// `(feature, a module using exactly that feature)`.
    const GATE_VECTORS: &[(Feature, &str)] = &[
        (
            Feature::SignExtension,
            "(module (func (result i32) i32.const 1 i32.extend8_s))",
        ),
        (
            Feature::SaturatingFloatToInt,
            "(module (func (result i32) f32.const 1 i32.trunc_sat_f32_s))",
        ),
        (
            Feature::MultiValue,
            "(module (func (result i32 i32) i32.const 1 i32.const 2))",
        ),
        (
            Feature::ReferenceTypes,
            "(module (func (result externref) ref.null extern))",
        ),
        (
            Feature::BulkMemory,
            "(module (memory 1) (func i32.const 0 i32.const 0 i32.const 0 memory.fill))",
        ),
        (
            Feature::ExtendedConst,
            "(module (global i32 (i32.add (i32.const 1) (i32.const 2))))",
        ),
        (
            Feature::Simd,
            "(module (func (result v128) v128.const i32x4 0 0 0 0))",
        ),
        (
            Feature::RelaxedSimd,
            "(module (func (param v128 v128) (result v128) \
               local.get 0 local.get 1 i8x16.relaxed_swizzle))",
        ),
        (
            Feature::Threads,
            "(module (memory 1) (func (result i32) i32.const 0 i32.atomic.load))",
        ),
        (Feature::MultiMemory, "(module (memory 1) (memory 1))"),
        (Feature::Memory64, "(module (memory i64 1))"),
        (
            Feature::FunctionReferences,
            "(module (func (param funcref) local.get 0 ref.as_non_null drop))",
        ),
        (
            Feature::Gc,
            "(module (func (result i32) i32.const 1 ref.i31 i31.get_s))",
        ),
        (Feature::Exceptions, "(module (tag $e) (func throw $e))"),
    ];

    fn decode_wat(src: &str) -> Module {
        let bin = crate::wat::assemble(src.as_bytes())
            .unwrap_or_else(|e| panic!("assembling {src:?} failed: {e:?}"));
        decode(&bin).unwrap_or_else(|e| panic!("decoding {src:?} failed: {e:?}"))
    }

    // ---- `br_table` label typing (T9a, from `br_table.wast`) -------------------------
    //
    // §3.3.5.8 asks for ONE operand sequence that satisfies every target. Two things fall
    // out of that, and the validator had both backwards.

    #[test]
    fn br_table_targets_need_not_be_related_to_each_other() {
        // `meet-bottom`. After `unreachable` the operands are bottom, a subtype of every
        // type, so an `f32` target and an `f64` one are both satisfiable at once. Comparing
        // the targets pairwise instead of against the operands rejected this valid module.
        let md = decode_wat(
            r#"(module (func
                 (block (result f64)
                   (block (result f32) (unreachable) (br_table 0 1 1 (i32.const 1)))
                   (drop) (f64.const 0))
                 (drop)))"#,
        );
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn br_table_keeps_the_operand_type_across_targets() {
        // `meet-funcref`. Checking a target used to push the TARGET's types back onto the
        // stack instead of the operands that were popped, widening it — so a later target
        // narrower than an earlier one saw `(ref null func)` where `(ref null $t)` was
        // required and the module was refused.
        let md = decode_wat(
            r#"(module (type $t (func))
                 (func (param i32) (result (ref null func))
                   (block $l1 (result (ref null func))
                     (block $l2 (result (ref null $t))
                       (br_table $l1 $l1 $l2 (ref.null $t) (local.get 0))))))"#,
        );
        assert_eq!(validate(&md), Ok(()));
    }

    #[test]
    fn br_table_still_rejects_a_target_the_operands_do_not_fit() {
        // The other side of dropping the pairwise check: with real (non-bottom) operands,
        // each target is still checked against them, so a genuinely wrong one is refused.
        let md = decode_wat(
            r#"(module (func
                 (block (result f64)
                   (block (result f32) (f32.const 1) (br_table 0 1 (i32.const 1)))
                   (drop) (f64.const 0))
                 (drop)))"#,
        );
        assert_eq!(validate(&md), Err(ValidateError::TypeMismatch));
    }

    #[test]
    fn br_table_targets_must_agree_on_arity() {
        let md = decode_wat(
            r#"(module (func
                 (block (result f32)
                   (block (i32.const 1) (br_table 0 1 (i32.const 0)))
                   (f32.const 0))
                 (drop)))"#,
        );
        assert_eq!(validate(&md), Err(ValidateError::TypeMismatch));
    }

    #[test]
    fn every_gate_vector_is_valid_with_all_features_on() {
        for (f, src) in GATE_VECTORS {
            let md = decode_wat(src);
            assert_eq!(
                validate_with_features(&md, &Features::all()),
                Ok(()),
                "the {f} vector must be a VALID module, else its rejection proves nothing"
            );
        }
    }

    #[test]
    fn clearing_one_flag_rejects_exactly_that_proposal() {
        for (f, src) in GATE_VECTORS {
            let md = decode_wat(src);
            let mut fs = Features::all();
            fs.set(*f, false);
            assert_eq!(
                validate_with_features(&md, &fs),
                Err(ValidateError::FeatureDisabled(*f)),
                "with {f} off, {src:?} must be refused naming {f}"
            );
        }
    }

    #[test]
    fn an_unrelated_flag_does_not_reject() {
        // Turning off SIMD must not disturb the sign-extension vector, and vice versa —
        // the gate has to be specific, not a blanket "post-1.0 rejected".
        let md = decode_wat("(module (func (result i32) i32.const 1 i32.extend8_s))");
        let mut fs = Features::all();
        fs.simd = false;
        fs.relaxed_simd = false;
        assert_eq!(validate_with_features(&md, &fs), Ok(()));
    }

    #[test]
    fn plain_validate_still_accepts_every_proposal() {
        // `validate` == `validate_with_features(.., all())`, so nothing pre-T8 changed.
        for (_, src) in GATE_VECTORS {
            assert_eq!(validate(&decode_wat(src)), Ok(()));
        }
    }

    #[test]
    fn a_disabled_proposal_is_caught_through_a_type_not_just_an_opcode() {
        // The subtle half: SIMD off must also refuse a module that merely *declares* a
        // v128 — a local, a global, or a parameter — with no vector instruction anywhere.
        // Gating only the 0xFD opcodes would let all three through.
        let mut fs = Features::all();
        fs.simd = false;
        fs.relaxed_simd = false;
        for src in [
            "(module (func (local v128)))",
            "(module (global (mut v128) (v128.const i32x4 0 0 0 0)))",
            "(module (func (param v128)))",
            "(module (type $t (func (result v128))))",
            // A block result and a typed `select` result, with no v128 OPCODE anywhere (`unreachable`
            // supplies the operands). Both are gated in `resolve_value_type`, which nothing pinned
            // until 2026-09-19 — deleting the gate there failed no test.
            "(module (func (block (result v128) (unreachable)) (drop)))",
            "(module (func (select (result v128) (unreachable)) (drop)))",
        ] {
            assert_eq!(
                validate_with_features(&decode_wat(src), &fs),
                Err(ValidateError::FeatureDisabled(Feature::Simd)),
                "{src:?} declares a v128 and must be refused with SIMD off"
            );
        }
    }

    #[test]
    fn a_gc_type_definition_is_refused_with_gc_off() {
        // Same shape for GC: a struct type in the type section, never instantiated.
        let mut fs = Features::all();
        fs.gc = false;
        assert_eq!(
            validate_with_features(
                &decode_wat("(module (type $s (struct (field i32))))"),
                &fs
            ),
            Err(ValidateError::FeatureDisabled(Feature::Gc))
        );
    }

    #[test]
    fn mvp_accepts_a_webassembly_1_0_module_and_refuses_the_rest() {
        // The floor is usable: a plain 1.0 module still validates with everything off.
        let md = decode_wat(
            "(module (memory 1) (table 1 funcref) (global (mut i32) (i32.const 0))
               (func (param i32 i32) (result i32) local.get 0 local.get 1 i32.add)
               (func (result i32) i32.const 0 i32.load))",
        );
        assert_eq!(validate_with_features(&md, &Features::mvp()), Ok(()));
    }

    /// Minimal unsigned-LEB128 encoder for the test byte-builders.
    fn write_uleb(out: &mut Vec<u8>, mut v: u32) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                out.push(b | 0x80);
            } else {
                out.push(b);
                break;
            }
        }
    }
}

#[cfg(test)]
mod failure_location_tests {
    use super::*;
    use crate::module::decode;

    fn md(src: &str) -> crate::module::Module {
        decode(&crate::wat::assemble(src.as_bytes()).unwrap()).unwrap()
    }

    /// The index is in the **function index space** (imports included), which is the numbering the
    /// CLI, `ref.func` and the name section all use — not the position within the code section.
    #[test]
    fn a_body_failure_reports_the_function_index_including_imports() {
        let m = md(concat!(
            r#"(module (import "e" "f" (func)) (func) "#,
            r#"(func (result i32) (i64.const 1)))"#
        ));
        assert!(validate(&m).is_err());
        // 1 import + the empty function + the bad one -> index 2.
        assert_eq!(last_failure_func_index(), Some(2));
    }

    /// A module-level failure has no function to blame, and must say so rather than point at
    /// whatever the previous module happened to leave behind.
    #[test]
    fn a_module_level_failure_reports_no_location() {
        let bad_body = md(r#"(module (func (result i32) (i64.const 1)))"#);
        assert!(validate(&bad_body).is_err());
        assert_eq!(last_failure_func_index(), Some(0));

        // Now a failure that is not in any body: a start function with the wrong signature.
        let bad_start = md(r#"(module (func $s (param i32)) (start $s))"#);
        assert!(validate(&bad_start).is_err());
        assert_eq!(
            last_failure_func_index(),
            None,
            "a module-level failure must not inherit the previous module's location"
        );
    }

    /// And a success must not leave a location behind for the next caller to misread.
    #[test]
    fn success_clears_the_location() {
        let bad = md(r#"(module (func (result i32) (i64.const 1)))"#);
        assert!(validate(&bad).is_err());
        assert!(last_failure_func_index().is_some());

        let good = md(r#"(module (func (result i32) (i32.const 1)))"#);
        assert!(validate(&good).is_ok());
        assert_eq!(last_failure_func_index(), None);
    }

    /// ⚠️ **T9a#9's fixture is INVALID, and this pins why.** `if (result f64)` whose arms both push
    /// `i32` is ill-typed (§3.3.5); the spec suite says so at `if.wast`'s
    /// `type-then-value-num-vs-num`. The punch list recorded it as "our type-checker is wrong,
    /// because the oracle assembles **and runs** them" — but the oracle's *execution* path does not
    /// validate. Its **validator** reports `TypeMismatch` on this same module, exactly as wasmrt
    /// does. Kept as a test so nobody re-opens it.
    #[test]
    fn the_t9a9_fixture_construct_is_genuinely_ill_typed() {
        let m = md(concat!(
            r#"(module (func (param f64 f64 f64) (result i32) "#,
            r#"local.get 0 local.get 1 f64.ge "#,
            r#"if (result f64) local.get 0 local.get 2 f64.le else i32.const 0 end "#,
            r#"return))"#
        ));
        assert_eq!(validate(&m), Err(ValidateError::TypeMismatch));
    }
}

#[cfg(test)]
mod wasmtime_shaped_diagnostic_tests {
    use super::*;
    use crate::module::decode;

    fn md(src: &str) -> crate::module::Module {
        decode(&crate::wat::assemble(src.as_bytes()).unwrap()).unwrap()
    }

    /// 🔒 **Parity with wasmtime, checked against the real tool.** wasmtime 47.0.2 on this module:
    ///
    /// ```text
    /// Invalid input WebAssembly code at offset 33: type mismatch: expected i32, found i64
    /// ```
    ///
    /// The offset is byte-identical because both count from the **start of the module**, so the two
    /// tools' numbers are directly comparable on the same file — which is the whole point of
    /// matching rather than inventing our own origin.
    #[test]
    fn the_offset_and_types_match_wasmtime_47() {
        let m = md(r#"(module (func (export "f") (result i32) i64.const 1))"#);
        assert_eq!(validate(&m), Err(ValidateError::TypeMismatch));

        let site = last_failure_site();
        assert_eq!(site.offset, Some(33), "wasmtime reports offset 33 for this module");
        assert_eq!(site.expected, Some(V::I32));
        assert_eq!(site.found, Some(V::I64));
        assert_eq!(site.func_index, Some(0));
    }

    /// The second case checked against the real tool: wasmtime reports **offset 61**, and the
    /// failing body is the third function. One data point could be a coincidence of encoding.
    #[test]
    fn the_offset_tracks_across_functions() {
        let m = md(concat!(
            r#"(module (func (export "a") (result i32) (i32.const 1))"#,
            r#" (func (export "b") (result i32) (i32.const 2))"#,
            r#" (func (export "c") (param f64) (result i32) (i32.const 1) (drop) (local.get 0)))"#
        ));
        assert_eq!(validate(&m), Err(ValidateError::TypeMismatch));

        let site = last_failure_site();
        assert_eq!(site.offset, Some(61), "wasmtime reports offset 61 for this module");
        assert_eq!(site.func_index, Some(2));
        assert_eq!((site.expected, site.found), (Some(V::I32), Some(V::F64)));
    }

    /// 🔒 W5 (2026-11-25): a module-level refusal — a limit, a page size, a constant expression, an
    /// element's function — at wasmtime's offset and in its words, and the body refusals whose words or
    /// order differed. Each module is one of the 4,000-corruption study's (two without the name section
    /// that followed their code); each offset and sentence is what `wasm-tools validate --features all`
    /// (wasmparser 0.263) printed for it, as given here.
    #[test]
    fn module_level_refusals_carry_wasmtimes_offset_and_words() {
        let h = |b: &[u8]| {
            let mut m = alloc::vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
            m.extend_from_slice(b);
            m
        };
        let cases: &[(&str, Vec<u8>, u32, &str)] = &[
            ("a table initializer that leaves nothing — at its `end`", h(&[0x04, 0x09, 0x01, 0x40, 0x00, 0x70, 0x00, 0xb8, 0xd0, 0x70, 0x0b]), 18, "type mismatch: expected funcref but nothing on stack"),
            ("a global initializer reading a local — at the local.get", h(&[0x06, 0x09, 0x01, 0x7f, 0x00, 0x41, 0x01, 0x20, 0x02, 0x6a, 0x0b]), 15, "constant expression required: non-constant operator: visit_local_get"),
            ("a global initializer leaving two values", h(&[0x06, 0x09, 0x01, 0x7f, 0x00, 0x41, 0x01, 0x41, 0xe9, 0x6a, 0x0b]), 18, "type mismatch: values remaining on stack at end of block"),
            ("a global initializer of the wrong type", h(&[0x06, 0x09, 0x01, 0x7f, 0x00, 0x43, 0x01, 0x41, 0x02, 0x6a, 0x0b]), 18, "type mismatch: expected i32, found f32"),
            // 🆕 2026-12-04: a block's, `if`'s, `try_table`'s or a typed `select`'s result `(ref $t)` naming no type,
            // in wasmparser's words (it said "index outside the decoded space"); offsets as wasm-tools 1.263
            ("a block result naming no type", h(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x0b, 0x01, 0x09, 0x00, 0x02, 0x63, 0x05, 0xd0, 0x70, 0x0b, 0x1a, 0x0b]), 23, "unknown type 5: type index out of bounds"),
            ("an if result naming no type", h(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x10, 0x01, 0x0e, 0x00, 0x41, 0x00, 0x04, 0x63, 0x05, 0xd0, 0x70, 0x05, 0xd0, 0x70, 0x0b, 0x1a, 0x0b]), 25, "unknown type 5: type index out of bounds"),
            ("a try_table result naming no type", h(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x0c, 0x01, 0x0a, 0x00, 0x1f, 0x63, 0x05, 0x00, 0xd0, 0x70, 0x0b, 0x1a, 0x0b]), 23, "unknown type 5: type index out of bounds"),
            ("a typed select naming no type", h(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x0f, 0x01, 0x0d, 0x00, 0xd0, 0x70, 0xd0, 0x70, 0x41, 0x00, 0x1c, 0x01, 0x63, 0x05, 0x1a, 0x0b]), 29, "unknown type 5: type index out of bounds"),
            ("a table initializer naming no type — at the ref.null", h(&[0x04, 0x09, 0x01, 0x40, 0x00, 0x70, 0x00, 0x01, 0xd0, 0x12, 0x0b]), 16, "unknown type 18: type index out of bounds"),
            ("a page size of 2^47 — at the memory", h(&[0x05, 0x04, 0x01, 0x08, 0x01, 0x2f]), 11, "invalid custom page size"),
            ("a shared memory with no maximum — the second memory", h(&[0x05, 0x05, 0x02, 0x00, 0x01, 0x06, 0x01]), 13, "shared memory must have maximum size"),
            ("a memory's minimum over its maximum", h(&[0x05, 0x04, 0x01, 0x03, 0x1c, 0x01]), 11, "size minimum must not be greater than maximum"),
            (
                "an element naming no function — at the index",
                h(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x04, 0x04, 0x01, 0x70, 0x00, 0x02, 0x09, 0x07, 0x01, 0x00, 0x41, 0x01, 0x0b, 0x01, 0x71, 0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b]),
                32,
                "unknown function 113: func index out of bounds",
            ),
            // the body refusals: an operand's words, and wasmparser's order of checks
            ("ref.eq on an empty stack", h(&[0x01, 0x05, 0x01, 0x60, 0x01, 0x6e, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x04, 0x01, 0x02, 0x00, 0xd3]), 24, "type mismatch: expected a type but nothing on stack"),
            (
                "ref.eq on an i64",
                h(&[0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x10, 0x01, 0x0e, 0x00, 0x42, 0x00, 0x42, 0x00, 0x42, 0x00, 0xd3, 0x00, 0xfc, 0x13, 0x1a, 0x1a, 0x0b]),
                29,
                "type mismatch: expected ref but found i64",
            ),
            (
                "an `if` naming no type, over an f32: the type first",
                h(&[0x01, 0x06, 0x01, 0x60, 0x00, 0x02, 0x7e, 0x7e, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x0e, 0x01, 0x0c, 0x00, 0x42, 0x01, 0x42, 0x02, 0x42, 0x03, 0xb5, 0x04, 0xfc, 0x13, 0x0b]),
                32,
                "unknown type: type index out of bounds",
            ),
            (
                "call_ref naming no type",
                h(&[0x01, 0x09, 0x02, 0x60, 0x00, 0x00, 0x60, 0x01, 0x64, 0x00, 0x00, 0x03, 0x02, 0x01, 0x01, 0x0a, 0x08, 0x01, 0x06, 0x00, 0x20, 0x00, 0x14, 0xf8, 0x0b]),
                30,
                "unknown type 1528: type index out of bounds",
            ),
            (
                "br_on_non_null to a label of i64s",
                h(&[0x01, 0x06, 0x01, 0x60, 0x00, 0x02, 0x7e, 0x7e, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x0e, 0x01, 0x0c, 0x00, 0x42, 0x00, 0xd6, 0x00, 0x42, 0x00, 0x42, 0x00, 0xfc, 0x13, 0x0b]),
                27,
                "type mismatch: br_on_non_null target does not end with heap type",
            ),
            (
                "a shuffle lane past 31, over one operand: the operands first",
                h(&[
                    0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7b, 0x03, 0x02, 0x01, 0x00, 0x0a, 0x2b, 0x01, 0x29, 0x00, 0xfd, 0x0c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                    0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0x8d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xfd, 0xae, 0x01, 0x0b,
                ]),
                42,
                "type mismatch: expected v128 but nothing on stack",
            ),
        ];
        for (what, bytes, offset, words) in cases {
            let r = crate::module::decode_validated(bytes, &Features::all());
            assert!(matches!(r, Err(crate::module::LoadError::Invalid(_))), "{what}: {r:?}");
            assert_eq!(last_failure_site().offset, Some(*offset), "{what}");
            assert_eq!(last_failure_message().as_deref(), Some(*words), "{what}");
        }
    }

    /// A shuffle's lane index past 31 is INVALID, not malformed (`simd_lane.wast`'s `assert_invalid`
    /// "invalid lane index"): refused by the validator, in wasmparser's words, at the instruction (W5).
    #[test]
    fn a_lane_index_past_its_shape_is_invalid_not_malformed() {
        let shuffle = |lane: u8| {
            let lanes = alloc::vec![lane; 16].iter().map(u8::to_string).collect::<alloc::vec::Vec<_>>().join(" ");
            alloc::format!("(module (func (result v128) (i8x16.shuffle {lanes} (v128.const i64x2 0 0) (v128.const i64x2 0 0))))")
        };
        let wasm = |src: &str| crate::wat::assemble(src.as_bytes()).unwrap();
        assert!(crate::module::decode_validated(&wasm(&shuffle(31)), &Features::all()).is_ok());
        let bad = wasm(&shuffle(32));
        assert!(decode(&bad).is_ok(), "decodes: the lane's range is validation's");
        let r = crate::module::decode_validated(&bad, &Features::all());
        assert!(matches!(r, Err(crate::module::LoadError::Invalid(_))), "{r:?}");
        assert_eq!(last_failure_message().as_deref(), Some("SIMD index out of bounds"));
        let extract = wasm("(module (func (result i32) (i32x4.extract_lane 4 (v128.const i64x2 0 0))))");
        assert!(matches!(crate::module::decode_validated(&extract, &Features::all()), Err(crate::module::LoadError::Invalid(_))));
        assert_eq!(last_failure_message().as_deref(), Some("SIMD index out of bounds"));
    }

    /// A success must leave nothing behind — the whole record, not just the function index. A stale
    /// offset would make the *next* failure point at the wrong instruction, which is worse than
    /// having no offset at all.
    #[test]
    fn success_clears_the_whole_record() {
        let bad = md(r#"(module (func (result i32) (i64.const 1)))"#);
        assert!(validate(&bad).is_err());
        assert!(last_failure_site() != FailureSite::default());

        let good = md(r#"(module (func (result i32) (i32.const 1)))"#);
        assert!(validate(&good).is_ok());
        assert_eq!(last_failure_site(), FailureSite::default());
    }

    /// A non-type-mismatch failure records where, and honestly reports no types rather than
    /// inventing a pair — the CLI falls back to the plain error text in that case.
    #[test]
    fn a_non_type_failure_reports_no_types() {
        let m = md(r#"(module (func (result i32) (i32.const 1) (i32.const 2)))"#);
        assert!(validate(&m).is_err());
        let site = last_failure_site();
        assert_eq!((site.expected, site.found), (None, None));
        assert_eq!(site.func_index, Some(0));
    }

    /// `ref.func` of an IMPORTED function has the type the import was declared with, exactly as a
    /// defined function's does. It was typed as the abstract `funcref`, so every valid use of an
    /// imported function as a `(ref $f)` — global, table, body — was refused. The last case is the
    /// no-false-positive half: a DIFFERENT concrete type must still be refused.
    #[test]
    fn ref_func_of_an_import_has_its_declared_type() {
        let v = |src: &str| {
            let md = crate::module::decode(&crate::wat::assemble(src.as_bytes()).unwrap()).unwrap();
            validate(&md)
        };
        for src in [
            r#"(module (type $f (func)) (import "" "" (func $1 (type $f))) (global (ref $f) (ref.func $1)))"#,
            r#"(module (type $f (func)) (import "" "" (func $1 (type $f))) (table 1 (ref $f) (ref.func $1)))"#,
            r#"(module (type $f (func)) (import "" "" (func $1 (type $f))) (elem declare func $1)
                 (func (result (ref $f)) (ref.func $1)))"#,
        ] {
            assert_eq!(v(src), Ok(()), "{src}");
        }
        assert_eq!(
            v(r#"(module (type $f (func)) (type $g (func (param i32))) (import "" "" (func $1 (type $f)))
                   (global (ref $g) (ref.func $1)))"#),
            Err(ValidateError::TypeMismatch)
        );
    }
}
