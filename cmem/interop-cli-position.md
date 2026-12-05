<!-- Part of the wasmrt ⇄ wazmrt swappability contract (interop.md is its entry point and holds the CONTRACT VERSION).
     Split from interop-cli-errors.md at v48 (2026-12-04) by moving the section verbatim, to keep each part under 25 KB. -->
# interop — §2.4b A flag with a required position

### 2.4b 🆕 A flag with a REQUIRED POSITION, written where it cannot apply, is an **ERROR** · 🔒 **OWNER DECISION 2026-09-19** · ✅ **CONTRACT VERSION 16**

> Owner, 2026-09-19: *"If the `--features <list>` has to go before the module, we need to identify
> that in the invocation and help sections for sure, and we need an error thrown when it is in the
> wrong location."*

**The rule.** Where a command accepts a flag **only** in one position, that flag appearing in a
**different host-flag position** stops the run: stderr names the flag **and the position it requires**,
and the exit status is **1**. It is never ignored, and never merely warned about. ⚠️ **Guest positions
stay untouched** (§2.4a as narrowed by v15) — after `--`, or after the first non-flag argument, the
token is the guest's.

🎯 **It also binds the HELP, which is half of what the owner asked for.** A flag with a required
position must state that position in the usage/invocation section, not only in its own entry further
down. *A constraint documented only where the reader already knows to look is not documented.*

**Today the only such flag is wazmrt's `--features`,** which must precede the module path. 🔒 The
reason it cannot simply be accepted in both places is recorded at its parse site and is a real one: in
run mode the export name must be `args[2]`, so a trailing flag region would silently change which mode
`wazmrt prog.wasm --dir .:/ add 2 3` selects for a module exporting both `add` and `_start`. Nor may it
be read from the trailing region at all — a guest's own `--features mvp` must never narrow the
language wazmrt accepts, the same reasoning that keeps `--no-verify` out of there.

| | wazmrt **before** (1.0.1 as shipped) | wazmrt **after** (this change) | wasmrt |
| --- | --- | --- | --- |
| `--features` before the path | ✅ applies | ✅ applies | ✅ applies (measured 2026-10-24, v35) |
| `m.wasm --features mvp` | ⚠️⚠️ **rc 0 — ran under the FULL feature set, in SILENCE** | ✅ rc 1, names the required position | ✅ rc 1, *"`--features` must come BEFORE the module path"* (v35) |
| `m.wasm --features=mvp` | ⚠️⚠️ **rc 0 — same** | ✅ rc 1 | — |
| `m.wasm --dir . --features mvp` | ⚠️⚠️ **rc 0 — same** | ✅ rc 1 | — |
| `m.wasm -- --features mvp` | rc 0 — the guest's | ✅ rc 0 — unchanged | — |
| `m.wasm guestarg --features mvp` | not warned by zH7 | ✅ unchanged (guest position) | — |

⚠️⚠️ **THE DEFECT THIS FOUND IS WORSE THAN THE MISSING ERROR, and it is why this is a contract row
rather than a help-text fix.** `--features` is the one wazmrt flag whose entire job is to **REFUSE**
modules — a smaller trusted computing base. Written after the path it was **silently dropped**, so a
user who asked for `mvp` got every proposal enabled, with **no error, no warning, and a successful exit
status**. 🎓 **That is the fail-OPEN direction on a security control**, the same shape as zH2's ignored
GC ceiling and as §2.4's `install --yes` trap. **zH7 did not catch it**: zH7 warns for names in
`flagRegion`'s lists, and `--features` is deliberately absent from them, so it fell between the two
mechanisms that exist to prevent exactly this. 🎓 *A rule that names the things it guards will not
guard the thing it does not name.*

✅ **Shipped in wazmrt** — `misplacedFeaturesFlag` in `src/main.zig`, pinned by two tests (one for the
rule, one proving its walk matches `flagRegion`'s), **inversion-proven**: stubbing the detector to
`return null` fails the first test, and the suite is green restored (767 tests, 4 skipped for the known
exFAT symlink cases). ⚠️ **wasmrt is not in breach** — it has no `--features` at the CLI at all (§2.2
already records that as *"wasmrt must expose"*). **This row binds it when it adds one.**

