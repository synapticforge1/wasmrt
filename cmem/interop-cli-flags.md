<!-- Part of the wasmrt ⇄ wazmrt swappability contract (interop.md is its entry point and holds the CONTRACT VERSION).
     Split from the one file on 2026-11-25 by moving each section verbatim (owner: "perform the work on W3"). -->
# interop — §2.2 Flags, with the §2.2f annex

### 2.2 Flags

- `--dir <host>[<sep>guest]`
  - wazmrt: ✅ **BOTH `:` and `::`**, and 🆕 **the host half has a GRAMMAR** (2026-09-21, v27): `./p` `../p` `.` `..`
    `/p`, plus `<letter>:/p`, `<letter>:\p` and `\\srv\share` **on Windows only**. A bare relative path (`data`) and a
    drive-relative one (`C:`, `C:Users`) are SYNTAX errors, rc 1, before the filesystem is touched
  - wasmrt: ✅ **BOTH `:` and `::`** (2026-09-19), never mistaking a drive letter
  - status: ⏳ **DIVERGED — wazmrt has narrowed and wasmrt has not.** ⚠️ The ambiguous case is **gone on wazmrt rather
    than documented**: `x:/` is drive `X:` because `x` alone is no longer a legal host path at all. ⚠️ **UNMEASURED on
    wasmrt: their column records no host-path grammar, so `--dir data:/m` is expected to run there and is rc 1 here** —
    which would make this the first CLI row where wazmrt is the stricter side. **The check, not the conclusion:** run
    `--dir data:/m`, `--dir C:`, `--dir C:Users` on wasmrt from a directory containing `./data` and compare rc. Mirror
    per §1a, owner-directed
- `--ro-dir`
  - wazmrt: same separator issue
  - wasmrt: same
  - status: ⚠️⚠️ as above
- **flag POSITION** relative to the module path
  - wazmrt: flags come **AFTER** the path — 🆕🔒 **and a wazmrt flag written where only the guest sees it is an ERROR,
    `rc 1`** (v26, owner 2026-09-20; it WARNED from zH7, 2026-08-19 until then); nothing after an explicit `--` is
    examined, which is now the whole escape hatch. ⚠️ **See §5 #12** — this contradicts §2.4a's *"guest positions are
    never examined"* and `prog.wasm install --yes` now fails
  - wasmrt: flags come **BEFORE** the path
  - status: ⚠⚠ **DIVERGENT AND LIVE — MEASURED 2026-08-19 (F3).** wasmrt silently passes a trailing `--dir` to the
    GUEST, so the sandbox is never granted and nothing warns.
- `--allow-symlink`
  - wazmrt: ✅
  - wasmrt: ✅
  - status: ✅ **AGREED** (both added 2026-08-10)
- `--env KEY=VALUE`
  - wazmrt: ✅ — 🔒 **the rule (v35, owner 2026-10-24, §5 #13): the guest sees ONLY the `--env` variables, nothing from
    the host; an entry must be `KEY=VALUE` with a non-empty KEY, else rc 1; a repeated KEY replaces the earlier entry in
    place (last wins), never a second entry.** ✅ **wazmrt FIXED to it the same day** (`putEnv`; measured before: `--env
    A` and `--env =x` reached the guest verbatim, and `--env A=1 --env A=2` gave it two `A` entries)
  - wasmrt: ❌ **the guest INHERITS the whole host environment** and `--env` adds to it: measured 2026-10-24, **111**
    variables with no `--env` (the host's) where wazmrt's guest sees **0**. Deliberate, with a test asserting it
    (`cli_review_regressions.rs`, `env_flags_add_to_the_inherited_environment_rather_than_replacing_it`). `--env A` is
    rc 1 ✅ and a repeated KEY replaces ✅; ❌ `--env =x` is accepted
  - status: ✅ **AGREED (v36, 2026-10-24): wasmrt FIXED it** (`cfeee31`). Re-run by the pen holder on both binaries,
    wasmrt built from that commit into a scratch target: no `--env` → 0 variables, `A=1 A=2` → 1, `A=1 B=2` → 2, `A=` →
    1, `A` and `=x` → rc 1, **identical on all six**. *(v35 read: "DIVERGENT — wasmrt must stop inheriting, and refuse
    an empty KEY".)* 🔒 The reason is the sandbox rule: a guest reaches only what is granted, and a shell's environment
    carries tokens. ⚠️ wasmrt's inherit test asserts the opposite and must be INVERTED, not deleted. *(A probe that
    exits with the bare variable count cannot tell "1 variable" from "refused, rc 1": exit with count + 10.)*
- `--max-memory <size>`
  - wazmrt: ✅
  - wasmrt: ✅ (measured 2026-10-24)
  - status: ✅ **AGREED (v35).** `1M` refuses a 2 MiB memory and `4M` admits it, rc 1 / rc 0 on both; an unparseable size
    (`lots`) is rc 1 on both
  - 🔒 **v42 (2026-12-01, letter C58): the size is a TOTAL per instance, at `memory.grow` as at instantiation** — summed
    over the memories of the instance that DEFINED them; an imported memory grows against its definer's budget. Until
    v42 both runtimes compared the ONE memory growing with the whole ceiling. wasmrt: ✅ 4.1.0. wazmrt: ✅ on `main`,
    unreleased (it ships with letter H47's step 1). Measured with C58's `two_wasi.wat` (two 1-page memories, each grown
    by 600): `--max-memory 64M` refuses the second grow, `128M` grants it — exit 0 / 11 on both
  - 🔒 **v43 (2026-12-01, letter H47 step 1): ONE byte budget for the memories AND the tables of the DEFINING
    instance** — their memories' bytes plus **8 bytes per table entry**, a fixed number (not the host's pointer
    size), at instantiation and at every `memory.grow` / `table.grow`. At instantiation, declared memories and tables
    that together exceed it are refused, at the table that does not fit (the memories alone are checked first, as
    before). Measured on wasmrt: `(memory 1) (table 1 funcref)` under `--max-memory 128K` — `table.grow 8191` → `1`
    (65,536 + 8,192 × 8 = 131,072 bytes, exactly the budget), `table.grow 8192` → `-1`. wasmrt: built, unreleased
    (its 5.0.0). wazmrt: ✅ built 2026-12-01, unreleased; the same 128K run gives the same two answers. ⚠️ The defaults (1 GiB; 2^27 entries = 1 GiB at 8 bytes) now share it.
  - 🔒 **v53 (2026-12-17, letter C66; owner: "set it at 8 bytes and properly note that in the contract"): the 8 bytes
    are NOTIONAL**, the same on both whatever each stores, as `--max-gc-bytes`' widths are. wazmrt stores 8 an entry,
    so its memories and tables hold at most the budget; wasmrt stores 16, so a table holds up to twice its charge,
    and memories and tables together up to about 2× the budget (rsxtk, `--max-memory 256`: a table at the entry cap
    peaked at 522 MB). The budget is where a run is REFUSED, the same on both; it is not a cap on host memory.
- `--max-table-elems <count>`
  - wazmrt: ✅
  - wasmrt: ✅ (measured 2026-10-24)
  - status: ✅ **AGREED (v35).** `10` refuses a 100-entry table and `1000` admits it, on both
  - 🔒 **v42 (2026-12-01, letter C58): the count is a TOTAL per instance, at `table.grow` as at instantiation**, summed
    over the tables of the defining instance, the same rule as `--max-memory`. C58's module, tables grown by 600 each:
    `1000` refuses the second grow, `2000` grants it, on both. wazmrt: ✅ on `main`, unreleased
  - 🔒 **v43 (letter H47 step 1): it stays a SEPARATE entry ceiling** beside `--max-memory`'s byte budget, so
    today's command lines keep working; a `table.grow` must pass both. wasmrt: built, unreleased. wazmrt: ✅ built,
    unreleased
- `--max-gc-bytes <size>` 🆕 **v43 (2026-12-01, letters H47 step 2, C61)**
  - the rule: bounds the NOTIONAL bytes of the GC objects — **8 per object** (a header) plus each field's or element's
    DECLARED width: i8 1, i16 2, i32 / f32 4, i64 / f64 8, v128 16, a reference 8; an array's element width × its
    length. Notional, not stored: each runtime keeps its own layout. **Default 256 MiB (2^28)** (wasmrt's
    proposal, wazmrt agreed: at most 4 GiB stored in wasmrt's 16-byte slots, 2 GiB in wazmrt's 8-byte ones). The
    same size syntax as `--max-memory`. Each runtime's object-count ceiling stays beside it.
  - charged to: the GC heap — per store in wasmrt, per instance in wazmrt, the SAME for a one-module CLI run (this
    contract's scope); a run that links modules is each runtime's own
  - 🔒 an array whose length the guest chooses is checked BEFORE its elements are allocated (wasmrt found
    `array.new` with length 2^30 asking the host for 16 GiB first; wazmrt's `array.new` / `array.new_default`
    allocated up to 2^32 − 1 slots before any check — fixed with this row; wazmrt measured the 2^32 − 1 case refused)
  - wasmrt: built, unreleased (its 5.0.0). wazmrt: ✅ built 2026-12-01, unreleased (`--max-gc-bytes 1K` refuses a 2,000-element
    i8 array, `4K` allows it)
  - the C ABI setter each runtime adds is NOT a contract row (§0: the C ABI is out of scope)
- `--preload NAME=PATH` 🆕 **v51 (2026-12-17, letter C68)**
  - the rule: instantiate PATH (`.wasm` or `.wat`) BEFORE the main module and publish its exports under NAME; the
    main module, and every later preload, imports from NAME. Repeatable; linked in the order written, so a preload
    imports only from those before it. In a WASI run, WASI answers every other function import (of a preload too);
    in an export call, nothing else is offered. Both halves must be non-empty: `lib`, `=x.wat` and `lib=` are
    errors, rc 1, "expected NAME=PATH".
  - 🔒 a preload RUNS (its start function executes), so it passes the same gates as the main module: the pin gate
    (§3) and validation under `--features`. Any failure (unreadable, refused, invalid, a link or instantiation
    failure) fails the run, rc 1, naming `--preload NAME`; a `proc_exit` in a start function ends the run with its
    status (§2.3). The ceilings apply to the whole run.
  - position: a host flag (§2.4a), so after the guest's first argument it is an error, the thirteenth exact name
  - the same as wasmtime 51.0.0's `--preload <NAME=MODULE_PATH>` on the measured cases (C68, v51's change)
  - wasmrt: released in 5.1.0 (2026-12-17). wazmrt: to build
- `--tcplisten <addr>` 🆕 **v54 (2026-12-17, W18)**
  - the rule: bind a TCP listener on `<addr>` (an IP and a port, e.g. `127.0.0.1:8080`; anything else rc 1) and hand
    it to the guest as the next fd AFTER its preopened directories (a libc finds preopens by asking fd 3, 4, … until
    one is not a directory, so a listener first would hide them). Repeatable, in order. A bind that fails fails the
    run, rc 1, before the guest starts. What the guest can do with it: §3.8 (`interop-wasi.md`); never connect out.
  - position: a host flag (§2.4a), so after the guest's first argument it is an error, the fourteenth exact name
  - wasmtime 51's legacy `-S tcplisten=<addr>` did this; 51 refuses it ("components do not support"), so no oracle
  - wasmrt: built 2026-12-17, unreleased (the next MINOR). wazmrt: to build
- `--features <list>`
  - wazmrt: 🔒🆕 **v39 (2026-10-24): the VALUE-TYPE rule is D2 2.2.0's `typeRules`** (wasm-tools 1.262's rule; owner:
    "wasm-tools' rule"). **wazmrt reads it from its definitions copy.** Every rule group needs ANY one of its features
    on:
    • `funcref` / `externref` need reference-types; as a table's or element segment's type, `funcref` needs nothing.
    • `(ref func)` / `(ref extern)` need reference-types AND function-references.
    • `(ref null? $t)` needs reference-types AND (function-references OR gc).
    • `exnref` and its forms need reference-types AND exceptions.
    • The GC types (`any` `eq` `i31` struct array, the bottoms) need reference-types AND gc.
    The encodings follow D2's `encodingRules`. *(v39 said "which wazmrt already met"; **v40 corrects it**: a table
    initializer was not gated, fixed 2026-10-24.)* Measured: wazmrt vs binaryang 2.2.0 over S1's corpus × 49 configs,
    **2,352 / 0 differ**; before the change it was 22 (all wazmrt accepting). Accepting less, so S1 −20 and the floor is
    **MAJOR** (wazmrt **4.0.0**). ✅ **AGREED on both:** wasmrt adopted the same rule (`cee7bd1`, owner-directed). Re-run
    by the pen holder on wasmrt **1.0.0** (`d0cb616`) against wazmrt 4.0.0: the D2 matrix is **2,352 / 0 differ**
    (`d2-matrix.ts --runtime`), and the CLI corpus is identical. — ✅ **AGREED (v38, 2026-10-24): wasmrt made the v37
    change** (`4162c52` + `daec1d6`) and the pen holder RE-RAN the row on both binaries, wasmrt built from `daec1d6`
    into a scratch target (§1a). Over `tests/behaviour` × D2's presets, `-all,<f>`, `all,-<f>` and `-all`, there were
    **2,352 judgements, 0 differ** (`cmem/probes/d2-matrix.ts --runtime`). The CLI corpus (`tests/cli`, 56 command
    lines, `--features` position included) was **identical**. ⏳ The TYPE rules both runtimes share await binaryang's
    answer to the matrix letter (sent 2026-10-24). — 🔒🆕 **v37 (2026-10-24): IMPLEMENTED in wazmrt — D2's names AND
    meanings** (binaryang D2 2.1.0 / D1 1.0.1, `docs/opcode-guide.md`): **(1)** every instruction is gated by its own D1
    `feature` and nothing else (a test holds all 582 to it; 141 differed before, every one a wasm-tools layer); **(2)**
    the names are D2's `cli` (`mutable-globals`, `saturating-float-to-int`, …; `annotations` and `code-metadata`
    accepted, switching nothing); **(3)** the presets are D2's `wasm1` `wasm2` `wasm3` `all` (⚠️ D2's `wasm3` has NO
    `threads`), with `mvp`, `lime1` and `-all` kept; **(4)** D2 `requires` is recorded, not enforced — and **gc no
    longer admits the INSTRUCTION `call_ref` with function-references off** (it still admits a typed reference, as the
    guide says); **(5)** the wasm-tools-only names are DEPRECATED aliases with a warning: `floats` → nothing (1.0 core),
    `bulk-memory-opt` → bulk-memory, `legacy-exceptions` → exceptions, `call-indirect-overlong` → reference-types,
    `gc-types` → gc, `mutable-global` → mutable-globals; the C ABI's values 20–24 stay valid and inert. Measured with
    the gate: spec conformance unchanged (288 files, 0 regressed); S1 `beh` +62 −2 (`wasm3` no longer accepts
    `threads.wat`; `lime1` no longer the overlong `call_indirect`), so the floor is **MAJOR**; no `run` line moved. ⏳
    **wasmrt migrates once, to this.** The text below is the history. 🔒 **v32 (2026-10-23): the VOCABULARY below is
    REVERSED by the owner, "we need to align with binaryang not wasm-tools"**: binaryang's D2 names become canonical,
    and the wasm-tools-only names stay as deprecated aliases for one minor release. 🔒 **v33: names AND meanings**
    (owner, 2026-10-23: "aligning with binaryang means its meanings also"): which feature gates which instruction
    follows D1's `feature` column, and the preset and dependency rules follow D2, not wasm-tools' measured ones. This
    answers wasmrt's §2.2m question. This row is rewritten when binaryang's FL1 settles D2's spellings. ⚠️ **wasmrt: do
    not implement v30's wasm-tools vocabulary in the meantime.** 🆕 **And it PRECEDES the module path, the only wazmrt
    flag that does; written after it is now an ERROR** (§2.4b, v16). 🆕🔒 **v30 (2026-09-21): wasm-tools' WHOLE
    vocabulary with wasm-tools' MEANINGS** — every name wasm-tools 1.259 accepts (component-model included;
    unimplemented proposals switch nothing), the presets `-all` `mvp` `wasm1` `wasm2` `wasm3` `lime1`, the group names
    (`bulk-memory` also switches `bulk-memory-opt`; `reference-types` also `call-indirect-overlong`), and **no
    configuration is refused** — only modules. Proven by `cmem/probes/feature-matrix.ts`: the same matrix run on both
    tools is **identical**
  - wasmrt: ✅ at the CLI, before the path (measured 2026-10-24, v35): `--features mvp` refuses a SIMD module and `all`
    admits it, rc 1 / rc 0 on both; written after the path it is rc 1 on both, so **§2.4b's position rule is met**. The
    VOCABULARY is v32's pending migration (§2.2m: 54 of 85 matrix lines differ, by v32's direction)
  - status: ⏳ **position AGREED; vocabulary and meanings migrate ONCE, to D2, at FL1** (v32/v33). *(Until v35 this cell
    read "absent at the CLI", stale since 2026-09-21, and asked wasmrt to match v30, which v32 reversed.)*
  - 🔒 **v44 (2026-12-01, letter C50 item 1; owner: "yes"): three ENCODING verdicts, as wasmrt 3.0.0 and wasm-tools 1.263:**
    under `all,-multi-memory`, `memory.size` / `memory.grow` with the memory index `80 00` and a load or store whose
    memarg flags carry `0x40` are REFUSED (multi-memory's encodings; they were accepted); under `all,-reference-types`,
    `return_call_indirect` with an overlong table index is ACCEPTED (D2 gates only `call_indirect`'s; it was refused).
    Measured on wazmrt with `cmem/probes/c50-feature-verdicts.ts`: all six cases (three, and their controls) agree with
    wasm-tools; each module stays valid under `all`. Unchanged: `wasm3` excludes threads, on both (D2). ✅ **AGREED in v45:**
    `atomic.fence` with a NONZERO reserved byte is refused on both — wasmrt since 3.0.0 (owner, 2026-11-24); wazmrt
    accepted it until v45 (it read the byte and ignored it; owner, 2026-12-01: "yes wazmrt should refuse it also"):
    `0xFE 0x03 0x01` is `MalformedFlag`, exit 1, at decode; `0x00` decodes. wazmrt's
    three verdicts: on `main`, unreleased.
- `--max-iterations <count>`
  - wazmrt: ✅ (2026-08-19)
  - wasmrt: ✅ (T9i, 2026-09-19)
  - status: ✅ **AGREED — §3.7a, v19**; re-measured 2026-10-24 (v35): `1000` stops `(loop (br 0))`, rc 1 on both, wasmrt
    naming the ceiling. *(The cell read "absent" until v35.)*
- `--` ends host flags, rest is guest argv
  - wazmrt: ✅ — 🆕 **and it is now the ONLY way to hand a wazmrt-flag spelling to the guest** (v26; see the position row
    below)
  - wasmrt: ✅ (measured 2026-10-24)
  - status: ✅ **AGREED (v35).** `m.wasm -- --yes x` gives the guest argc 3 on both; `m.wasm install --yes` is rc 1 on
    both (v26/v28)
- `--pins <path>`
  - wazmrt: ✅ — 🔒 **a DB named by `--pins` that cannot be read is an ERROR, `FileNotFound` included, in every mode**
    (v35, owner 2026-10-24: §5 #14). ✅ **FIXED in wazmrt the same day**; before it a missing file meant "no DB", and the
    module ran unverified in silence unless `--verify enforce`
  - wasmrt: ✅ refuses, rc 1, *"cannot read pin DB"*, in every mode (measured 2026-10-24)
  - status: ✅ **AGREED (v35)** — wasmrt's behaviour was the right one, and wazmrt took it. The DEFAULT paths keep
    "missing = unmanaged" (§3.3), because there nobody asked for a DB
- `--verify off|warn|enforce`
  - wazmrt: ✅
  - wasmrt: ✅ (measured 2026-10-24)
  - status: ✅ **AGREED (v35).** A typo (`enforc`) is rc 1 on both; a pinned module runs under `enforce`; an unpinned one
    is refused under `enforce`, and under `warn` with no TTY to confirm, on both
- `--no-verify`, `--yes`
  - wazmrt: ✅
  - wasmrt: ✅ (measured 2026-10-24)
  - status: ✅ **AGREED (v35).** Under `warn` the unpinned module runs, with a warning, on both; under `enforce` `--yes`
    does not override, rc 1 on both

⚠️ **THE `--dir` SEPARATOR IS A SWAPPABILITY BREAK THAT IS LIVE TODAY**, and it has nothing to do with
verification. `--dir .:/` is a working wazmrt invocation; on wasmrt the single colon is not the
separator. Each side has a real reason: a single `:` is ambiguous with a Windows drive letter
(`--dir C:\data:/data`), which is why wasmrt chose `::`.

🔻 **CORRECTED 2026-08-19 (F4), and the correction is folded in here by the pen-holder rather than left
in the annex** — because a refuted claim that stays in the table is what the next reader quotes. This
paragraph asserted *"it does not error; it preopens the wrong thing"* and **that was wrong**. Measured:
`wasmrt wasi --dir <host>:/s <module>` → `rc=1`, `wasmrt: cannot preopen <host>:/s: errno 29`. **It
fails LOUDLY.** The divergence is real and still needs the both-accept-both fix below, but its
consequence is a **clean failure**, not a silent mis-preopen — so it is downgraded from ⚠️⚠️ to ⚠️.
🎓 *The claim had been carried since v1 and was written from READING the code.* It is the **third**
read-not-verify error across the two projects in two days, and it is precisely why §1 rule 4 says a row
is verified by RUNNING both.

**AGREED RESOLUTION: both accept both.** Prefer `::`; fall back to a single `:` when the spec contains
no `::` **and** the split is not a drive letter. Converging on one spelling would break existing
invocations of the other, which is the opposite of swappable.

⚠⚠ **THIS ROW IS IN TENSION WITH v14 (§2.4a-i) AS OF 2026-09-19, AND IS FLAGGED RATHER THAN CHANGED.**
*"the split is not a drive letter"* is a **resemblance rule about a flag's VALUE** — the parser looks
at `C:\data:/data` and decides which colon the user meant. The owner's v14 instruction (*"no 'looks
like' built in"*) is written about options; this is the same mechanism one level down, and
🎓 **it is the single place in this contract where a heuristic is not just tolerated but AGREED.**
⚠️ **It is left standing until the owner rules — §5 #10.** Repealing an agreed row by implication is
exactly the unilateral move §1 forbids, and the alternatives are not free either: requiring `::`
everywhere breaks existing wazmrt invocations, and erroring on every ambiguous `:` breaks
`--dir .:/`, which is the form the docs use.

#### ⚠️⚠️ 2.2z — **`--dir .:/` DOES NOT WORK ON wazmrt, and it is the example wazmrt's own `--help` prints** (found by the pen-holder, 2026-09-19, v20)

**Measured, then confirmed in the source.** `wazmrt prog.wasm --dir .:/` →
`error: --dir '.:/': FileNotFound`. The spec was never split; the whole string was taken as the host
path. `--dir .::/` fails too (`--dir '.:'`). **wazmrt accepts NEITHER documented separator form.**

**The cause, from `src/main.zig`:** the split takes the **last** `:` **only when its index is > 1** —

```zig
if (std.mem.lastIndexOfScalar(u8, spec, ':')) |i|
    if (i > 1) .{ spec[0..i], spec[i + 1 ..] } else .{ spec, spec }
```

`i > 1` is the **Windows drive-letter guard**: it stops `C:\tmp` being split into `C` + `\tmp`. But in
`.:/` the colon is at index **1**, so a one-character *relative* host path is indistinguishable from a
drive letter and is silently not split. `--dir ./:/` works, because the colon moves to index 2.

| invocation | wazmrt | wasmrt |
| --- | --- | --- |
| `--dir .` | ✅ rc 0 | ✅ rc 0 |
| `--dir .:/` **(wazmrt's own help example)** | ⚠️⚠️ **rc 1, FileNotFound** | ✅ rc 0 |
| `--dir .::/` | ⚠️⚠️ **rc 1, FileNotFound** | ✅ rc 0 |
| `--dir ./:/` | ✅ rc 0 | ✅ rc 0 |

🎓 **THREE THINGS THIS IS, and they are worth separating.**
1. **A live defect**, not a divergence: wazmrt's documented invocation fails against wazmrt.
2. **A refuted contract claim.** §2.2 has said since v1 that *"`--dir .:/` is a working wazmrt
   invocation"*, and it was **written from reading, never run** — the *fourth* read-not-verify error
   across the two projects, and the second one found in this file's own text.
3. 🔒 **§5 #10 made concrete.** This IS the "looks like a drive letter" heuristic the owner's v14
   no-"looks like" rule put in tension, and here it **gives a wrong answer on ordinary input**. The
   decision is still the owner's — but it is no longer a hypothetical cost. ⚠️ **A fix that only adds
   `::` would leave this defect standing**, since `.:/` fails for a reason that has nothing to do with
   which separator is preferred.

⏳ **wazmrt's half is now two things, not one:** accept `::`, **and** stop mis-guarding a one-character
relative host path. Tracked at Track B → B-b.

### 📎 2.2f — wasmrt ANNEX (2026-09-20, unnumbered — regime A): **a flag row verified on PARSING is not verified**

Found by a validator review, not by a coordination pass, which is why it is here: the `--features` row
in §2.2 reads ✅ **DONE · both vocabularies resolve, same seeding, same layering refusals, must come
BEFORE the module path**. Every word of that is measured and true, and the flag was still **applied by
one of the three wasmrt paths that judge a module**.

| command | wazmrt (measured 2026-09-20) | wasmrt, before | wasmrt, after |
| --- | --- | --- | --- |
| `<rt> --features mvp simd.wasm` (summarize) | refuses: *uses the 'simd' proposal, which --features excludes* | `validation OK` | refuses, naming `simd` |
| `<rt> --features mvp simd.wasm f` (call an export) | refuses | **ran it and printed `7`** | refuses |
| `<rt> wasi --features mvp simd.wasm` | refuses | refuses | refuses |

**The break was wasmrt's**, and it was live: the same command line ran on one runtime and was refused by
the other, which is exactly what §2's working test forbids (*change only the program name and the
invocation must do the same thing*). Fixed in wasmrt — `call_export` and `print_summary` now judge under
`flags.features`, like `run_wasi_loaded` always did — and pinned by
`crates/wasmrt/tests/cli_features_are_applied.rs`, one test per path, mutation-verified.

🔒 **No contract change is proposed.** The row's *content* was right; what failed was its verification.
The rule this adds is for §4's checks, and it applies to every flag row in §2.2: **verify by asserting
on what the command DID — the verdict, the exit status, the output — in every position AND on every
path the flag claims to govern.** §4.10's "test the spellings, not the flag" plus "and test the PATHS".
⏳ For wazmrt's session: worth re-running §2.2's other rows the same way (`--dir`, `--max-*`,
`--verify`, `--env`), since a flag that is parsed and dropped looks identical to one that works.

