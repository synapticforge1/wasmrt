<!-- Part of the wasmrt ⇄ wazmrt swappability contract (interop.md is its entry point and holds the CONTRACT VERSION).
     Split from the one file on 2026-11-25 by moving each section verbatim (owner: "perform the work on W3"). -->
# interop — §6 Change log, v28 to v15 (continued)

- **28** ⏳
  - date: 2026-09-21
  - change: 🔒 **TWO OWNER DECISIONS.** **(1) §5 #12 CLOSED: §2.4a is AMENDED to match the code.** Guest positions after
    the first non-flag argument are examined for **exact** wazmrt flag names, and a match is an error; only what follows
    `--` is never examined. `prog.wasm install -- --yes` is the spelling. Verified by running: exact `--yes` rc 1;
    `--yess`, `--Yes`, `--dirs` and `-- --yes` rc 0. 🎓 *A rule is amended to describe the code when the code is the
    decision; the "never examined" text had been false since 2026-08-19.* **(2) §1e REVISED: wazmrt `1.0.2` SHIPS BEFORE
    wasmrt reaches `1.0.1`** — the 1.0.1 rendezvous recorded the same morning is superseded; see §1e for what that
    leaves open. ⏳ **PENDING MIRROR.**
- **27** ⏳
  - date: 2026-09-21
  - change: 🔒 **OWNER: THE `--dir` HOST HALF HAS A GRAMMAR, AND §5 #10 IS CLOSED — the heuristic is DELETED, not
    exchanged.** Accepted: `./p` `../p` `.` `..` `/p`, plus `<letter>:/p`, `<letter>:\p`, `\\srv\share` **on Windows
    only**. A **bare relative** path (`data`) and a **drive-relative** one (`C:`, `C:Users`) are syntax errors, reported
    **before the filesystem is touched** — v14's rule is that a malformed argument throws, and a typo coming back as
    `FileNotFound` sends the user to the filesystem to debug a spelling. 🔑 **Why this closes a row that had three
    costed options and no good one:** once `data` is illegal, `<letter>:` can only be a drive, so the resemblance rule
    is unnecessary rather than tolerated. **The owner's framing was "the same semantics TypeScript accepts"; the
    measured answer was a STRICTER SUBSET of it** — Node does not validate paths, it *resolves* them
    (`path.resolve("data")` succeeds), so literal parity would have re-admitted the exact spelling that caused the
    ambiguity. 🚨 **A SECOND DEFECT, found while gating the first and never suspected: `splitPreopen` had NO platform
    branch**, and `x86_64-linux-gnu` + `aarch64-macos` both cross-compile clean — a drive-letter rule was shipping to
    platforms with no drives, where `\` is an ordinary filename byte. The platform is now a **parameter**, not a read of
    `builtin`, so **both matrices are under unit test from either host** (806/810 passing, +2). ⚠️ **What that does NOT
    buy: wazmrt has still never been RUN on POSIX** — no CI exists in this repo at all, and `wasi.zig`'s
    `isAbsoluteTarget` / `escapesRelative` still split on `\` and read `t[1] == ':'` as drive-qualified on every
    platform. Reading says those are fail-CLOSED (they over-refuse legal POSIX names rather than granting access); that
    is a reading, not a measurement, and it is the open item. 🩹 **Also shipped: a Git Bash diagnostic.** MSYS rewrites
    `--dir ./data:/m` to `.\data;M:\` before wazmrt sees a byte (measured against three shells; PowerShell and cmd pass
    argv verbatim), so the corrupted path in the error read as a wazmrt bug. A `;` in a failing spec now adds a note
    naming the cause. **`::` is the only separator MSYS leaves alone**, so `--help` now prints `.::/` — which is also
    wasmrt's preferred spelling, so the fix moved toward the contract rather than away. 📐 Size gate: exe **+2,048**,
    lib +22, dll +0, ceilings raised in the same commit. ⏳ **PENDING MIRROR — and for the first time it runs the other
    way, with wazmrt the stricter side.** ⚠️ wasmrt's actual behaviour here is **UNMEASURED**; the check is in the §2.2
    row.
- **26** ⏳
  - date: 2026-09-20
  - change: 🔒 **FOUR OWNER DECISIONS, AND THE CLI QUESTION IS CLOSED FROM BOTH ENDS.** **§5 #2 CONFIRMED — and wasmrt
    is SYNCING ITS CLI TO wazmrt's**, which finishes the additive plan (wazmrt's half landed in B-c4). **§5 #6
    CONFIRMED** — the `aa2769b8` (was `7ce0dcd2`) attribution record stands; nothing for an agent to do, since wazmrt
    does not write to that tree. **§5 #7 DECIDED: coordination runs ONE SESSION AT A TIME**, with the boundary restated
    by the owner — *"we do not modify the other project unless specifically requested"*, §1a unchanged and now doubly
    stated. **§5 #11 DECIDED: zH7 ERRORS** — ✅ wazmrt shipped it the same day (`misplacedHostFlag`, `rc 1`, byte-neutral
    in ReleaseSmall). 🚨 **AND SHIPPING IT OPENED §5 #12, MEASURED RATHER THAN PREDICTED:** `wazmrt prog.wasm install
    --yes` now errors, which **contradicts §2.4a's "guest positions are never examined"** and the `install --yes` case
    §2.4 records. The old #11 row called that trade and was right. 🎓 §2.4a's "never examined" was **already not
    literally true** — zH7 warned about these same tokens from 2026-08-19; #11 changed the verdict, not the examination,
    and that is what made the contradiction visible. Three ways out are written into §5 #12 with a recommendation. ⚠️
    **§5 #10 IS STILL OPEN** — whether v14's "no looks like" reaches flag VALUES, i.e. `--dir`'s drive-letter fallback.
    It was not part of this round. 🔒 **Separately, and not a contract row: the RETIRED ORACLE's scope is settled** — it
    covers the sibling `wasmrt` only; the eight other reference projects may be studied, and behavioural measurement of
    anything was never restricted.
- **25** ⏳
  - date: 2026-09-20
  - change: 🚨 **TWO wazmrt DEFECTS THAT BROKE BINARY INTEROP IN BOTH DIRECTIONS, found by assembling the SPEC corpus
    with both toolchains and comparing bytes** (`ff856744`, Track B-a). **(1)** A block type that is a **non-null
    abstract ref** was emitted as wazmrt's INTERNAL enum tag — `(ref any)` is `0x64 0x6E` and wazmrt wrote `0x66`, which
    is not a wire encoding of anything. Our decoder read it back happily; **the sibling refused those bytes outright**
    (*"decode failed: unsupported instruction opcode"*), so wazmrt was producing modules no other runtime could load.
    **(2)** `any.convert_extern` and `extern.convert_any` had their **wire bytes swapped** in four places that all
    agreed — encoder table, decoder, doc comments, and `validate.zig`'s own switch on the raw byte. ⚠️ **That one was
    wrong in BOTH directions**: modules wazmrt assembled were refused by every other runtime, and correctly-encoded
    modules from any other toolchain were refused **here**. Fail-closed each way, which is why nothing noticed. 📌
    **Neither is a contract ROW** — §0 keeps internal design out of scope and neither is a CLI or security surface —
    **but both are recorded, because they are exactly the class §3.1 exists to protect: bytes that must mean the same
    thing to both runtimes.** 📊 Spec-corpus byte agreement went 1,807 → **2,121 of 2,141**; the residual 20 are two
    legal shorthand choices, cross-decoded on both runtimes with both encodings and documented at `roadmap.md` → B-a. ✅
    **The real-world `.wat` parity claim is UNCHANGED at 954/954** — none of these constructs occurs there, which is
    precisely why that corpus could not find them. 🛠️ The check is committed as `tools/emitter-diff.mjs`, optional and
    outward-reaching like the Bake Off.
- **24** ⏳
  - date: 2026-09-20
  - change: ✅ **§2.1 — THE SUBCOMMAND SPELLINGS ARE IN, AND THE 2026-09-19 LIST IS NOW EMPTY** (`b35940cb`, Track B-c4).
    `wazmrt run <module> <export> [args…]`, `wasi [flags] <module> [-- argv]`, `wat <file.wat> [-o out]`, `wast
    <file|dir>… [-v]` — all four **additive**, with every bare-path form verified unchanged, so a command line written
    for either runtime now runs on both. 🔑 **`run` and `wasi` are aliases onto the EXISTING paths**, not copies: they
    set a mode and move the argument index, and everything after is parsed by the same code, so the verify gate,
    `--features`, `--max-iterations` and Z1/Z2/Z3 apply identically whichever spelling was used. 🔒 **The named modes do
    NOT fall back** — `run m.wasm nosuch` on a module that also exports `_start` would otherwise run `_start` with
    `nosuch` as guest argv and exit 0, which is §2.3's failure in a new position; the bare form's guard stays narrow
    because there the word really might be argv. 🆕 **`wat` closes §2.1's *"wazmrt must grow it"* row**; measured from
    the sibling rather than assumed, it writes **nothing** without `-o` and only reports the size. ⚠️⚠️ **The one real
    trap, recorded because it is fail-OPEN:** `wasi`'s leading flags are moved behind the path as `lead ++ tail` — `tail
    ++ lead` would place them after an explicit `--`, handing `--dir` to the guest as argv so the run proceeds **with no
    preopen and no message**. It is a named function with its own inversion-proven test, and confirmed end to end. 🧹
    Also fixed: the unknown-flag hint advised *"use `--` to pass it to the guest"* from `.wast`, summarize, `wat` and
    `run`, none of which have guest argv — a §2.5-class untruth in a diagnostic, now per-mode. 📏 exe +9,216, **lib +0,
    dll +0** — none of this is in `root.zig`, so CLI convergence costs the embed artifacts nothing. ⏳ **wasmrt's copy is
    still at 10 — PENDING MIRROR**, and §2.1's `pin` row remains wasmrt's half.
- **23** ⏳
  - date: 2026-09-20
  - change: ✅ **B-d IS FIXED and the two pin listings are now IDENTICAL IN LENGTH — 1,467 lines each** (`35d8aa4b`).
    `(type N)` naming a type the module has not declared yet is checked against the **finished** type space instead of
    an empty one, so `bindgen_fixtures/fnany_50.wat` and `hostfn_50.wat` are refused here exactly as wasmrt refuses
    them, with a dedicated `InlineTypeUseMismatch` rather than a generic *"bad module field"*. 📊 **Cross-runtime parity
    is therefore total: `.wat` 954 of 954, `.wasm` 513 of 513, nothing in one listing and not the other.** 🔑 The cause
    was time-of-check, not a missing check: the text format's type index space is the declared `(type …)` defs *plus*
    every implicitly interned signature, appended as they are met, so a check run where the typeuse is parsed can be
    looking at an empty space — it skipped itself and deferred to a downstream verdict the emitter then prevented from
    ever arriving. ⚠️ **The fix is "ask later", NOT "refuse a forward reference"**: a forward `(type N)` whose inline
    signature *agrees* with what lands at N is legal and wasm-tools assembles it, so that case is pinned by its own
    assertion — a blanket refusal would have passed every failing case and broken the legal one. 🔒 **The out-of-range
    hand-off is kept and is now truthful** — wasm-tools assembles `(func (type 5))` in a module with no types and
    **both** runtimes refuse those bytes at decode, verified by running both. ⬜ **Still open on wazmrt: the four
    subcommand spellings (§2.1)** — Track B-c4, and it is the last row of the 2026-09-19 measurement.
- **22** ⏳
  - date: 2026-09-20
  - change: ✅ **Z4 IS CLOSED — `.wat` pin digests are PORTABLE** (`1bfdc6f5`, §3.1m-r). Re-measured with the same
    command on the same tree, the sibling rebuilt from its committed `01d0dc42` (was `ab13ba975`) into a scratch target:
    **954 of 954 comparable `.wat` files agree, up from 2; 0 differ.** 🔑 **The v17 annex named ONE cause and there were
    THREE**, and the other two were reachable only by the gate — `mathlib.wat`, the file the byte-for-byte diagnosis was
    run on, has neither an unused data segment nor a tag, so neither could appear in it. 🎓 *A single-file confirmation
    proves the cause it finds and says nothing about the ones it cannot reach.* **(1)** the `name` section was never
    emitted — twelve subsections now are, with the shape **read off a wasm-tools-assembled module** rather than
    recalled, and label entries keyed by the block's **ordinal in the body** (counting unnamed blocks), never by stack
    depth; **(2)** the data-count section was emitted for **every** module with a data section — legal, and 3 bytes no
    other assembler writes — now emitted exactly when a body names a segment, per §5.5.16; **(3)** an imported
    function's implicit type was interned **after** every tag's, because tags intern during the field loop and imports
    interned in a pass after it — now interned at the import, in source order alongside the tags, with defined functions
    still a later pass, which is what wasm-tools does. ⚠️ **§3.1's operator note inverts: `.wat` pins no longer have to
    be made per runtime.** 🚨 **AND A NEW wazmrt DEFECT THE RUN FOUND (B-d), which is why the count is 954 and not
    956:** `(type N)` naming an undeclared type in an import's typeuse is refused by wasmrt and **silently mis-bound by
    wazmrt** — `__host_print`, written `(param i32 i32)`, is emitted as `(param i32 i32 i32 i32) (result i32)`, rc 0.
    `checkInlineTypeUse` skips itself when the index is not interned *yet* and defers to a downstream verdict the
    emitter then prevents. **A §2.5-class failure and wazmrt's to fix.** ⬜ **Still open on wazmrt: the four subcommand
    spellings (§2.1)** — Track B-c4.
- **21** ⏳
  - date: 2026-09-19
  - change: ✅ **wazmrt ADOPTS: Z1, Z2, Z3, the `--dir` fix, the pin DB order + warning, and wasm-tools' feature
    vocabulary** (`f780ad27`, `3fb36c7a`). Z1 fails with rc 1 naming the export; Z2 says `unknown flag` in every host
    position with no path-guessing, and leaves guest positions alone; Z3's header is neutral. §2.2's `--dir` is fixed
    per the owner's §5 #10 ruling — a drive letter is **exactly one ASCII letter at the start**, so `.:/` splits and
    `C:\tmp` does not, and `::` is accepted. §3.3's lookup is shared-path → own-path → **warn when the sibling's DB
    exists and ours does not**, as a pure function with all eight combinations tested. §2.2's `--features` resolves
    wasm-tools' whole vocabulary. 🚨 **AND A SECURITY DEFECT FOUND WHILE DOING IT, recorded because it is a
    contract-surface failure: `--allow-symlink` was missing from the shared flag list, so `wazmrt start.wasm
    --allow-symlink --verify enforce` RAN AN UNVERIFIED MODULE, rc 0**, where the same line without it correctly
    refuses. The flag region ended at it and every later host flag went unseen — `--max-iterations` dropped too. 🎓 *The
    "one list, because a second copy would drift" comment sat directly above that list; the list was in one place and
    the parser was reading a different vocabulary.* ⬜ **Still open on wazmrt: Z4 (§3.1m) and the subcommand spellings
    (§2.1)** — Track B-c2 and B-c4.
- **20** ⏳
  - date: 2026-09-19
  - change: ✅ **§2.1/§2.2 — wasmrt's COLUMN IS GREEN (T9e); wazmrt's halves are what remain.** Verified by building
    wasmrt's committed code into the pen-holder's own scratch target (nothing written to their tree, §1a) and running
    it: bare `<module> <export>` returns **5**, `.wast` by extension, `pin <file>`, **both `--dir` separators**, and
    **both feature vocabularies**. 🎯 **F1 IS CLOSED** — measured live earlier in this same session, fixed hours later.
    ⏳ **Outstanding on wazmrt:** the four subcommand spellings (all → `cannot read 'run'`), `::`, the hyphenated feature
    vocabulary (`bulk-memory-operations` → `unknown proposal`), and Z1–Z4. ⚠️⚠️ **NEW DEFECT FOUND BY THIS PASS — §2.2z:
    `--dir .:/` DOES NOT WORK ON wazmrt, and it is the example wazmrt's own `--help` prints.** The split guard is `i >
    1` (a Windows drive-letter guard), so a **one-character relative host path** is indistinguishable from a drive
    letter and is never split; `./:/` works, `.:/` does not. 🎓 **Three things at once:** a live defect, a §2.2 claim
    carried since v1 that was **written from reading and never run** (the fourth such error across the two projects),
    and 🔒 **§5 #10 made concrete** — the "looks like a drive letter" heuristic giving a wrong answer on ordinary input.
    ⚠️ **Adding `::` alone would not fix it.** 📌 **`multi_table` recorded as an OBSERVATION, not a row** — §0 puts
    engine modelling out of scope — but the observable consequence is stated: the same `--features` line does not gate
    the same thing on both. **REOPEN** when one accepts a module the other refuses on that basis.
- **19** ⏳
  - date: 2026-09-19
  - change: ✅ **§3.7a IS CLOSED — wasmrt implements the execution bound (T9i), and this closes §5 decision #5.**
    Re-verified by the pen-holder by RUNNING both on the same bytes at `--max-iterations 1000000`: `(loop (br 0))` and
    `(func $f (return_call $f))` **both trap on both runtimes**, rc 1, each message naming the ceiling and how to raise
    it. The differential table that opened the section — wazmrt trapping, wasmrt hanging — is green in every cell. 🔬
    **wasmrt re-measured the default on its own corpus** rather than adopting it: green at `1<<20`,
    `return_call`/`return_call_ref` failing at `1<<19`, 36 failures at `1<<14` — **the same shape as wazmrt's descent**,
    so `1<<30` is a measured default on both rather than a shared guess. ⚠️ **The C ABI takes `0` as "leave the
    default", not "unlimited"** — an embedder must not disarm a ceiling with a zero, while a person at a terminal may.
    **Recommended, not binding** (§0 keeps the C ABI out of scope); if wazmrt picks the other convention it must be
    **documented**. 🎓 **A lesson that sharpens §4 check 6:** the pen-holder's first run put the flag in a guest
    position, it never applied, and the run exited **1** from an argument-count error — **an `rc != 0` assertion would
    have called that the bound working.** Assert the trap.
- **18** ⏳
  - date: 2026-09-19
  - change: 🔒 **OWNER: THE PIN DB PATH IS DECIDED — §3.3, and §5 decision #1 CLOSES.** `/etc/wasmtk/pins` ·
    `C:\ProgramData\wasmtk\pins`, named for the deployment both runtimes ship inside, **each runtime's own path kept as
    a fallback**, and 🔒 **a loud warning when a runtime finds no DB where its sibling would have found one** instead of
    quietly computing `armed = false`. ✅ wasmrt implements exactly that (T9e) as a pure function with a
    mutation-verified test. 🎓 **This was the most dangerous unresolved row in the file since v1, and what closes it is
    the WARNING, not the path.** A shared path alone still fails silently during a part-migrated deployment — the binary
    swaps, the DB sits at the sibling's old path, and `armed = false` is an ordinary state with no error attached. *The
    failure mode was never "no DB"; it was "no DB, and no reason to think that is wrong."* ⏳ **wazmrt to adopt the order
    AND the warning AND a test that the warning fires** — ⚠️ **adopting only the path is the dangerous partial fix**,
    closing the both-new case and leaving the migration window, which is the window an operator is actually in. Track
    B-b.
- **17** ⏳
  - date: 2026-09-19
  - change: ⚠️⚠️ **Z4 — `.wat` PIN DIGESTS ARE NOT PORTABLE BETWEEN THE TWO RUNTIMES, and it is wazmrt's to fix.** §3a
    said to make the `.wat` agreement a **test** rather than an assumption; run, it fails. wasmrt measured 2 agree / 529
    differ over 535 files; 🔬 **the pen-holder re-ran it over the whole 959-file `wasmtk` tree and got the same shape: 2
    agree, 952 differ.** ✅ **The diagnosis is confirmed byte-for-byte, not taken on trust:** wasmrt's assembled
    `mathlib.wat` hashes to its own pin digest, and the same bytes under `wasm-tools strip --all` hash to **wazmrt's pin
    digest exactly**; `objdump` shows the sole difference is a 2020-byte `custom "name"` section. 🎯 **The exceptions
    prove the mechanism — the only two files of 959 that agree are the only two with zero `$identifiers`**, so there are
    no names to emit and no section to differ by. 🔒 **It fails CLOSED** (a `.wat` pinned under one runtime is *refused*
    under the other), so it is an operational break, not a hole — **but only `.wasm` pins are portable until it is
    fixed**, and an installer pinning `.wat` must pin per runtime. 📬 **The ask: emit the `name` section from the
    identifiers the text carries**, as wasm-tools and wasmtime do — 🔒 which also matches the owner's standing direction
    **not to discard information the source carries**. ⚠️ **Z4 is not "match wasmrt's bytes"; it is "stop throwing the
    names away"** — the digests converging is the test, not the goal. Track B-b.
- **16** ⏳
  - date: 2026-09-19
  - change: 🔒 **OWNER: A FLAG WITH A REQUIRED POSITION, WRITTEN WHERE IT CANNOT APPLY, IS AN ERROR — §2.4b.** *"we need
    an error thrown when it is in the wrong location."* The flag must also state its position in the
    **usage/invocation** section, not only in its own entry — *a constraint documented only where the reader already
    knows to look is not documented.* ⚠️⚠️ **Found a live fail-OPEN defect in wazmrt, which is why this is a contract
    row and not a help-text fix:** `wazmrt m.wasm --features mvp` exited **0** having run under the **FULL feature
    set**, silently. `--features` is the one flag whose entire job is to REFUSE modules, so a user asking for a smaller
    trusted computing base got everything enabled with no error, no warning and a success status. 🎓 **It fell between
    the two mechanisms built to prevent exactly this:** `flagRegion` deliberately excludes `--features` (so a guest's
    own `--features mvp` can never narrow the language), and zH7 warns only for names in those same lists — *a rule that
    names the things it guards will not guard the thing it does not name.* ✅ **Shipped in wazmrt**
    (`misplacedFeaturesFlag`), two tests, inversion-proven, suite green at 767. ✅ **wasmrt is not in breach** — it has
    no CLI `--features` yet; the row binds it when it adds one. 🆕 **§4 gains check 11**, written to assert the **exit
    status** rather than the message, because the fault being guarded is a *successful* run that ignored the flag.
- **15** ⏳
  - date: 2026-09-19
  - change: 🔒 **OWNER NARROWS §2.4a THE SAME DAY IT WAS WRITTEN — after the module path, a SINGLE DASH is the
    guest's.** Position 3 now splits by **dash count**: an unknown **`--flag`** errors; a **`-flag`** is guest argv and
    needs no `--`, so `prog.wasm -la` runs. 🎯 **The reasoning is a closed enumeration, not a preference:** *every* host
    flag legal after the path is double-dash (`--dir`, `--ro-dir`, `--env`, `--max-*`, `--pins`, `--verify`,
    `--no-verify`, `--yes`, `--features`, `--allow-symlink`); the single-dash names `-h`/`-v` are first-argument-only
    (§2.4); and the subcommand flags (`wast -v`, `wat -o`) live in modes with **no guest argv**. So a single-dash token
    there **cannot be a host flag** — nothing to disambiguate. ⚠️ **The cost is recorded, not smoothed over:** a
    mistyped `-dir /tmp` now reaches the guest silently. 🔒 **The owner was offered a "looks like a host flag" warning
    for precisely that case and refused it**, which is the same decision as v14 arriving from the other direction — *a
    near-miss list is itself a thing that would drift between two runtimes.* ✅ **The narrowing REMOVES work from wazmrt
    rather than adding it:** passing `-la` to the guest is what wazmrt already does, and pre-narrowing v11 would have
    had us break it. 🚨 **§1c HAPPENED AGAIN, DURING THIS PASS, AND IT IS THE REASON THIS ROW IS SEPARATE FROM v11.**
    wasmrt's session recorded the narrowing in its copy while this session was folding the **pre-narrowing** text in as
    v11 — two sessions, one hour, each correctly editing only its own copy (§1a held; nothing was destroyed this time).
    🎓 **§1a fixed the destructive half of the collision and did nothing about the wasted half**, which is what §1c
    predicted and what §5 #7 proposes to close. v11 is left standing and amended here rather than rewritten: **their
    copy already records that wazmrt folded in the wide text as v11**, so editing v11 in place would make the two
    histories disagree about what happened.
