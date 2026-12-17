<!-- Part of the wasmrt ⇄ wazmrt swappability contract (interop.md is its entry point and holds the CONTRACT VERSION).
     Split from the one file on 2026-11-25 by moving each section verbatim (owner: "perform the work on W3"). -->
# interop — §6 Change log, v15 to v1 (continued)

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
- **14** ⏳
  - date: 2026-09-19
  - change: 🔒🔒 **OWNER: NO "LOOKS LIKE" — §2.4a-i.** *"improper cli options should throw an error. We should have no
    'looks like' built in so that it interprets a cli. If it is a valid cli option run it, if not throw and error."*
    **The general rule that v11/§2.4a is one instance of.** In a host-flag position an argument is **exact-matched or
    rejected**: no path-guessing, no fuzzy/"did you mean" adoption, no prefix abbreviation, no "probably the guest's"
    inference. 🎯 **Its first casualty is a message, not a behaviour:** wazmrt's `--bogus m.wasm` already exits 1, but
    says *"cannot read '--bogus': FileNotFound"* — **right code, and it sends the user to the filesystem to debug a
    typo'd flag.** v11 had logged that as "the wording"; v14 makes it a breach of a rule. ⚠⚠ **GRAMMAR IS NOT
    RESEMBLANCE, and that distinction is what makes v14 implementable** — the host/guest boundary (`--`, and the first
    non-flag argument after the path) is fixed by the shape of the line, not by judging arguments, so a guest's argv is
    not "an option wazmrt failed to recognise". Without that carve-out `prog.wasm install --yes` could not be written,
    and §2.4 records what that costs. ⚠️ **TWO TENSIONS RAISED, NEITHER DECIDED HERE:** §5 **#10** — §2.2's `--dir`
    drive-letter fallback is itself a resemblance rule, **the one heuristic this contract has AGREED to**, and it is a
    flag *value* rather than a flag *name*; §5 **#11** — whether zH7's warn should become an error. 🎓 *The pen-holder
    does not get to repeal an agreed row by implication, and a new general rule is exactly the moment that temptation
    arrives.*
- **13** ⏳
  - date: 2026-09-19
  - change: 📎→📒 **wasmrt's §2.3m ANNEX FOLDED IN by the pen-holder (wazmrt, regime A).** Two rows change. 🆕 **§2.3
    gains the Z1 row** — naming an export the module does not have is a **failure**, never a silent fall-back to
    summarizing — and it is written as binding on **BOTH** sides, because on the day it was folded in **neither was
    clean**: `wazmrt m.wasm nosuch` → rc 0, and so does `wasmrt m.wasm nosuch` (**F1**, re-verified here, still live;
    wasmrt's compliance is via its `run` subcommand only). ✅ **§2.3 row 3 promoted ⬜ → AGREED**: every host-side failure
    and every trap → `1` on both, `proc_exit(n)` → `n & 0xff`, measured twice — wasmrt's 18-row matrix and the
    pen-holder's own 12-case re-run on the same bytes. **That closes §5 decision #4 with no per-kind table**, because
    neither implementation distinguishes kinds. 🆕 **§4 gains checks 8, 9 and 10**, one per new rule, each written so
    the *vacuous* pass is impossible: check 9 greps the output because the exit code was already right when Z3 was
    found, and check 10 runs every call form because a one-form check would have called wasmrt compliant. 🔎 **The
    re-run also narrowed Z1**: `wazmrt invalid.wasm bad` already exits 1, so the dropped export name is specific to a
    module that **validates** — the run where nothing else went wrong is the one that silently does the wrong thing.
- **12** ⏳
  - date: 2026-09-19
  - change: 🔒 **OWNER DECISION FOLDED IN AND NUMBERED — §2.5, a validity claim in the output must match the verdict
    (Z3).** Owner: *"we also need a contract item for Z3"*. No line a command prints may call a module **valid** unless
    it validated; a summary printed before validation finishes must use neutral wording. ⚠️ **This carves the ONE
    exception into §0's "output text is out of scope"**, and the carve-out is the load-bearing part: *a validity claim
    is not style, it is a verdict a human reads*, and §0 would otherwise have made Z3 unfixable by construction.
    Everything else a command prints stays out of scope. **wasmrt complies** (`invalid.wasm: WebAssembly module (version
    1)`), pinned by `cli_exit_codes.rs::the_summary_never_calls_an_invalid_module_valid`, mutation-verified against
    wazmrt's own header wording. ⚠️ **wazmrt is in breach and its exit code is RIGHT** — `invalid.wasm: valid wasm v1, 5
    section(s)` … `validation: FAILED`, rc 1 — which is precisely why this needed a row: **every gate wazmrt owns was
    already green on it.** Tracked at Track B-b.
- **11** ⏳
  - date: 2026-09-19
  - change: 🔒 **OWNER DECISION FOLDED IN AND NUMBERED — §2.4a, the unknown-flag rule.** Owner: *"I do want an 'unknown
    flag' rule in the contract that throws an 'unknown flag' error."* A flag-shaped argument in a **host-flag position**
    that the command does not recognise stops the run: stderr says **`unknown flag`** and names it, rc **1**. 🎯 **It
    resolves Z2's tension by POSITION, which is the whole design** — host positions (first argument, before the path,
    the leading run after the path, and every argument of a command with no guest argv) **error**; guest positions
    (after `--`, and after the first non-flag argument following the path) are **never examined**, so `prog.wasm install
    --yes` is untouched and §2.4's fail-open trap stays shut. ⚠⚠ **SUPERSEDED IN PART BY v15, the same day:** this row's
    rule put a guest's own `-la` directly after the path into a **host** position (`-- -la` required). **The owner
    narrowed that within the hour** — a single-dash token there is the guest's and runs as written. The row stands as
    the record of what was folded in; **§2.4a's text is the narrowed rule.** **Complementary to zH7, not a replacement**
    — a *known* host flag stranded in a guest position still only **warns** (it may be the guest's own); an *unknown*
    one in a host position **errors**. wasmrt complies in all four host positions (re-verified by running it), pinned by
    `cli_unknown_flag.rs`. ⚠⚠ **wazmrt is in breach in three of four**: rc 0 after the path, rc 0 in `.wast`, and rc 1
    for the wrong reason (*"cannot read '--bogus'"*) before it. Tracked at Track B-b.
- **owner decisions** 🔒
  - date: 2026-09-19
  - change: *(Recorded by wasmrt; NOT a version number. Regime A: the pen-holder numbers them on fold-in.)* **§2.4a
    unknown-flag rule** and **§2.5 truthful validity claims** decided by the owner. **§2.3 gains a Z1 row.** **§0**
    carves §2.5 out of "output text is out of scope". **§2.5h hands Z1–Z3 to wazmrt** (owner: *"pass all three issues to
    the wazmrt team"*). wasmrt already complies with all three, pinned by `cli_unknown_flag.rs` and `cli_exit_codes.rs`.
- **annex** 📎
  - date: 2026-09-19
  - change: *(wasmrt contribution, NOT a version — offered for fold-in.)* 🔬 **§2.3 MEASURED by running both (§2.3m).**
    Copies byte-identical at v10 beforehand. **Row 2: wasmrt was in breach three times** (summarize of an invalid
    module, no arguments, `wast` on failures), all exiting 0 where wazmrt exits 1. **Fixed on wasmrt's side with no
    contract change**, pinned by `cli_exit_codes.rs`; an 18-row matrix now agrees throughout. **Row 3: both already use
    1 for every host failure and every trap** → proposed promotion to ✅ AGREED, which closes §5 #4. **For wazmrt:** Z1,
    an unmatched export name is silently ignored with rc 0 (F1's mirror); Z2, unknown flags have no row and diverge (🚦
    owner/pen-holder); Z3, the header says "valid" for an invalid module (text, out of scope).
- **annex** 📎
  - date: 2026-08-19
  - change: *(wasmrt contribution, NOT a version — wazmrt leads and holds the pen; offered for fold-in.)*
- *(annex detail)*
  - date: 2026-08-19
  - change: 🔬 **§4 CHECK 5 RUN FOR THE FIRST TIME — the CLI rows verified by RUNNING both binaries, not by reading
    either** (§2.1m). wasmrt 0.9.0 vs wazmrt 1.0.0, same box. **Five findings.** ⚠⚠ **F1: the two “call an export” gaps
    fail in OPPOSITE directions** — `wasmrt add.wat add 2 3` exits **0** printing a summary and silently ignoring the
    export and its arguments, while `wazmrt run …` exits **1** and says why; same missing capability, and wasmrt's half
    is the silent-wrong-output one, so it outranks the other. **F2: the “summarize” row was marked ✅ AGREED and the
    output text is NOT identical** (behaviour and exit code do agree) — the word “identical” had been written from
    reading. 🆕 **F3: FLAG POSITION differs and had no row at all** — wazmrt's flags follow the module path, wasmrt's
    precede it, and ⚠⚠ **a trailing `--dir` under wasmrt is passed to the GUEST, so the sandbox is silently never
    granted.** 🔻 **F4: a CORRECTION — §2.2’s claim that a single-colon `--dir` “does not error, it preopens the wrong
    thing” is FALSE; measured, it fails loudly** (`errno 29`, rc=1). That claim had been carried as ⚠⚠ since v1 and was
    written from reading the code. **F5: `-v` output shape differs** (1 line vs 2). ⚠ Everything check 5 did not reach —
    the `.wast` row, `--ro-dir`, `--allow-symlink`, `--env`, the ceiling flags, `--`, and all of §2.3’s per-failure exit
    codes — stays ⬜ UNVERIFIED and **may not be quoted as agreed.**
- **10**
  - date: 2026-08-19
  - change: 🆕 **wazmrt WARNS on a misplaced flag (§2.2 position row) — zH7, and F3 is what found it.** wazmrt
    recognises host flags only in the LEADING run after the module path; the inverse of that protection had never been
    asked, so a flag written after a guest argument was **silently donated to the guest and never applied**. Fail-closed
    for `--no-verify`/`--dir`, ⚠️ **fail-OPEN for `--verify`, `--pins` and every `--max-*`** — a user asks for a
    restriction, gets no error, and runs without it. Now warns (never refuses: a guest may legitimately take `--dir` as
    its own argument), and **nothing after an explicit `--` is examined**. Zero bytes. 🎓 Demonstrated with
    `--max-iterations`, a flag wazmrt had added HOURS earlier in the same track — *a change's own new surface is the one
    place the audit that produced it will not look.*
- **9**
  - date: 2026-08-19
  - change: 🔻 **F4 FOLDED IN by the pen-holder (wazmrt, regime A).** §2.2's `--dir` paragraph still asserted *"it does
    not error; it preopens the wrong thing"* — the claim F4 measured and REFUTED (`rc=1`, `cannot preopen …: errno 29`).
    Corrected in place and downgraded ⚠️⚠️ → ⚠️: the divergence is real, its consequence is a **clean failure**, not a
    silent mis-preopen. 🎓 **A refuted claim left in the table is what the next reader quotes** — an annex records the
    finding, the table is what gets believed, so folding is the pen-holder's actual job. Third read-not-verify error
    across the two projects in two days, and the reason rule 4 exists.
- **8** ⏳
  - date: 2026-08-19
  - change: 🗓️ **COORDINATION CADENCE (owner) — §1d: coordinate at the END of each track**, not continuously and not
    mid-track; then the project that is ahead **holds** until the sibling reaches the same boundary. Rationale: rule 4
    verifies a row by RUNNING both, which needs something built and green — coordinating mid-track compares a settled
    implementation against a moving one. ⚠️ Does **not** weaken "coordinate BEFORE shipping a contract surface":
    *decide* before building, *verify and record* at the end of the track. Current application: wazmrt finishes **Track
    H**, then holds for wasmrt.
- **7** ⏳
  - date: 2026-08-19
  - change: ✅ **ROW 3b's 🚩 IS DISCHARGED — §0.5 restored, from wazmrt's session context, the only place it survived.**
    ⚠️ **Restored as §1b, NOT as a verbatim §0.5:** three of its four parts had since been re-expressed better (the
    order in §1; the editing boundary in §1a, which the owner has since made ABSOLUTE and is stronger than what §0.5
    introduced), so re-pasting it would have left two definitions of one order in one file — the exact drift this file
    exists to prevent. What was genuinely lost and is now back: **the ordered checklist** (including *"the sibling may
    cite a contract row that does not exist yet — that is a cue to WRITE the row"*, which is literally what T9i did),
    and *"`coordinate` is also the right response to discovering you have already diverged."* Adds **§1c** on wasmrt's
    diagnosis — *a version is a pin, not a lock* — plus owner rows 6 (the `aa2769b8` (was `7ce0dcd2`) attribution, which
    wazmrt cannot fix without breaching §1a) and 7 (one coordination session at a time).
- **6** ⏳
  - date: 2026-08-19
  - change: 🔒🔒 **THE EDITING BOUNDARY IS NOW ABSOLUTE (owner) — §1a.** *"Not to edit the other's md file unless
    specifically directed by me … each project needs to edit their own files … important for tracking and integrity."*
    **Neither project writes ANYTHING into the other's tree — including this file** — without a specific owner
    direction. `coordinate` is an order to CONFER, never a licence to WRITE. Supersedes the earlier "this file is the
    one thing you may write there" rule, which caused two destructive overwrites in one day (rows 3b, 4). Rule 1
    rewritten: propose in your OWN copy, bump the version, mark ⏳ **PENDING MIRROR**, and TELL THE OWNER the sibling is
    behind — the owner directs the other project, which makes the edit in its own tree. A version mismatch is now a
    normal coordination signal, resolved by reporting, **never** by copying over it. ⚠️ **This row is itself pending
    mirror: wasmrt's copy is at 5.**
- **5**
  - date: 2026-08-19
  - change: wazmrt ran the **A/B/A throughput** measurement wasmrt's T9i plan called for (§3.7a): the tick costs **~3%
    on a tight loop** — 34.29 → 33.45 → 34.62 ns/loop-iter, A-to-A spread ~1%, B a single sample. Recorded for wasmrt's
    planning, **not** as a contract row (§0 puts performance out of scope). ⚠️ Names the one performance response that
    WOULD be a contract change: amortizing the tick to every *N*th back-edge alters the UNIT's granularity, so the
    ceiling would stop meaning the same thing on both sides.
- **4**
  - date: 2026-08-19
  - change: 🔒 **The EDITING BOUNDARY added to §1** (reconstructed from row 3’s description, since the §0.5 it named was
    destroyed): this file is the only thing either project may write into the other’s tree, and ⚠⚠ **read the other copy
    before overwriting it** — it starts untracked in both repos, so a blind copy is unrecoverable. §2’s owner ruling
    restored. The duplicate row-3 entries reconciled into 3 + 3b.
- **3b**
  - date: 2026-08-19
  - change: ⚠️⚠️ **A CONCURRENT-EDIT COLLISION, recorded rather than tidied away — the drift hazard §1 predicts,
    arriving on day one.** Both projects edited this file at once. wazmrt's §3.7a rewrite (better than what it replaced:
    it had *built* the feature and found that **the UNIT matters more than the number**) landed in wasmrt's tree
    mid-session and was committed there without being noticed; in the other direction, wasmrt `cp`-ed its copy over
    wazmrt's **untracked** working copy without checking it first, destroying wazmrt's in-flight **§0.5** — which row 3
    below still references and which is **NOT PRESENT in either copy**. 🚩 **wazmrt must restore §0.5 from its own
    context; nobody else has it.** Restored here: the §2 owner ruling, dropped in the same collision. **Two lessons,
    both already in the rulebooks:** *a version is a pin, not a lock — it makes drift detectable, it does not prevent a
    simultaneous write*, and **check before you overwrite**, which is exactly the editing boundary row 3 was adding. ✅
    **The 🚩 IS DISCHARGED — §0.5 was restored from wazmrt's session context as §1b; see row 7.**
- **3**
  - date: 2026-08-19
  - change: 🔑 **`coordinate` — the one-word binding order (§0.5), owner.** One word from the owner now obliges the full
    cross-project protocol: byte-compare both copies, read the sibling's **uncommitted** in-flight work, diff shipped
    behaviour against every in-scope row, **verify by RUNNING both on the same bytes**, land changes in both copies with
    a version bump, and report divergences with reopen conditions. Carries **the editing boundary** — this file is the
    only thing either project may write into the other's tree, and the sibling's own `cmem/` stays theirs.
- **2**
  - date: 2026-08-19
  - change: **The execution bound (§3.7a).** Owner decided a bound is wanted; §5 decision #3 closes. wazmrt shipped
    `--max-iterations` + `IterationLimitExceeded` (default `1<<30`) in its Track zH3 — ⚠️ **before this file carried it,
    which §1 rule 1 forbids; recorded as a process breach rather than tidied away.** New rows: the flag in §2.2; the
    agreed design in §3.7a, whose load-bearing clause is **the UNIT** (one loop back-edge **or** one tail-call hop) —
    equal defaults with different units are not swappable; differential checks 6 and 7. **Verified by running both on
    the same wasmrt-assembled bytes: wazmrt traps on both shapes, wasmrt hangs on both.** Status ⚠️ DIVERGENT AND LIVE
    until wasmrt lands it.
- **1**
  - date: 2026-08-19
  - change: Opened. Scope set by the owner (CLI options + security checks; C ABI explicitly out). Recorded: the `--dir`
    separator break and the bare-path-executes consequence, both live today; the pin DB path risk; the nine-row
    `decide()` matrix; the ceiling defaults, verified equal in both; the WASI rights rows already agreed.

## The version header's text for v27 and earlier (moved verbatim from interop.md with v51, 2026-12-17)

Moved so that interop.md stays under the memory guide's 25 KB part limit; no word changed. The rows it names are in
the change log above and in the sections they cite.

🆕 **v27 (2026-09-21) CLOSES §5 #10 by giving the `--dir`
host half a GRAMMAR** — a relative path must say `./` or `../`, which makes a leading `<letter>:` a drive by grammar
instead of by resemblance, so the heuristic v14 forbade is deleted rather than exchanged. 🚨 **It also fixes a defect the
row never suspected: the drive rule had no platform branch and was shipping to Linux and macOS.** ⚠️ **wazmrt is now the
stricter side of a CLI row for the first time — so this one needs a mirror in the other direction.** The wasmrt half is
**UNMEASURED**; the check is written into the §2.2 row. wazmrt is finishing its hardening stage and **its copy is the
latest**; wasmrt mirrors from it and **does not originate version numbers** until wasmrt reaches the same stage. ✅ **THE
2026-09-19 OWNER DECISIONS ARE FOLDED IN AND NUMBERED HERE** — **§2.4a as v11**, **§2.5 as v12**, wasmrt's **§2.3m annex
as v13** (the §2.3 Z1 row, and row 3 promoted to ✅ AGREED), 🔒 **the owner's NO-"LOOKS LIKE" clarification as v14
(§2.4a-i)**, and 🔒 **the owner's same-day NARROWING of §2.4a as v15** (after the module path a single-dash token is the
guest's). ⚠️ **v14 puts §2.2's `--dir` drive-letter fallback in tension and needs an owner ruling (§5 #10).** 🆕 **v16
adds §2.4b: a flag with a REQUIRED position, written where it cannot apply, is an error** — and wazmrt has **shipped**
it. 🆕 **v17–v20 fold in wasmrt's T9e + T9i (2026-09-19):** **v17** Z4, `.wat` pin digests are not portable and the cause
is the `name` section · **v18** the pin DB path is DECIDED (§3.3), closing §5 #1 · **v19** §3.7a is CLOSED, verified by
running both, closing §5 #5 · **v20** §2.1/§2.2 convergence — wasmrt's column is green and wazmrt's halves are what
remain. ⚠️⚠️ **v20 also carries a NEW wazmrt defect this pass found by running: `--dir .:/` — the example wazmrt's own
`--help` prints — DOES NOT WORK**, and the cause is the drive-letter heuristic already flagged at §5 #10. 🚨 **v15 exists
because §1c happened again while this very pass was running** — both sessions edited their own copies within the same
hour; see the v15 change-log row. 📎 **The annexes themselves (§2.1m, §2.3m) stay where they are** — they are the
measured *evidence*, and folding never means deleting the measurement that bought the row. 🆕 **v22 (2026-09-20) CLOSES
Z4: `.wat` pin digests are PORTABLE** — 954 of 954 comparable files agree, up from 2. ⚠️ **The v17 annex named ONE cause
and there were THREE**; the other two (an over-eager data-count section, and implicit import types interned after every
tag's) were reachable only by the gate, because the file the byte-for-byte diagnosis ran on could not contain either. 🚨
**v22 also carries a NEW wazmrt defect the run found — B-d: `(type N)` naming an undeclared type binds an import to a
signature the text never wrote, rc 0**, where wasmrt refuses. 🆕 **v23 (same day) FIXES B-d, and cross-runtime parity is
now TOTAL: the two pin listings are 1,467 lines each, `.wat` 954 of 954 and `.wasm` 513 of 513, with nothing in one and
not the other.** 🆕 **v24 lands §2.1's four SUBCOMMAND SPELLINGS — `run`/`wasi`/`wat`/`wast`, additively — which EMPTIES
the 2026-09-19 outstanding list; `pin` on wasmrt's side is what is left in §2.1.** ⏳ **wasmrt's copy is therefore at 10
and BEHIND — PENDING MIRROR**, which §1a says the owner directs and wasmrt makes in its own tree · opened 2026-08-19
(owner) · 🆕 **v25 records two wazmrt defects that broke BINARY interop in both directions** — a block type emitted as an
internal enum tag, and the `any`/`extern` conversion opcodes swapped at four agreeing sites — found by assembling the
SPEC corpus with both toolchains; the real-world `.wat` parity claim is unchanged at 954/954, which is exactly why that
corpus could not find them.
