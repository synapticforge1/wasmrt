// SPDX-License-Identifier: MIT OR Apache-2.0
// Execution against another wasmrt build, on generated modules: this build's register machine against an
// oracle CLI, by default the stack machine of a release before 5.2.0 (W16 item 6; it replaces `regs-diff.ts`,
// which compared the two machines in one build while both existed).
//
// `wasm-tools smith` generates a valid module that always terminates (`--ensure-termination`), every function
// exported. Each exported function is called with the same arguments by both CLIs. Exit status, stdout and
// stderr must be identical: the two must not differ in a result, a trap or its offset.
//
// Two shapes, alternating: every other module is straight-line code (`--allowed-instructions` without control),
// whose calls return values to compare; the rest use every kind, so control flow, calls, traps and their
// offsets are compared (random code with calls mostly recurses to "call stack exhausted", which compares the
// whole backtrace). Traps are disallowed in both (`--disallow-traps`), so a call runs on past its first load.
//
//   bun scripts/exec-diff.ts --oracle path/to/old/wasmrt [modules] [path/to/wasmrt] [--all-features]
//
// The oracle is any other wasmrt CLI: build the last release's tag into its own target directory. By default
// the generator keeps to the core, multi-value, sign extension, saturating conversions and bulk memory;
// `--all-features` adds SIMD, references, exceptions and tail calls. Needs `wasm-tools` on PATH. Exits non-zero
// on a difference and keeps that module in the scratch directory it names.
//
// ⚠️ A difference is a defect in one of the two, or a change of wording between them: read the message before
// calling it either.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { releaseWasmrt } from "./target-dir.ts";

const argv = process.argv.slice(2);
const all = argv.includes("--all-features");
const oi = argv.indexOf("--oracle");
if (oi < 0 || !argv[oi + 1]) {
  console.error("exec-diff: --oracle <path to another wasmrt CLI> is required");
  process.exit(2);
}
const oracle = resolve(argv[oi + 1]);
const pos = argv.filter((a, i) => !a.startsWith("--") && i !== oi + 1);
const N = Number(pos[0] ?? 200);
const wasmrt = resolve(pos[1] ?? releaseWasmrt());

const CORE = [
  "--simd-enabled=false",
  "--relaxed-simd-enabled=false",
  "--reference-types-enabled=false",
  "--exceptions-enabled=false",
  "--tail-call-enabled=false",
  "--gc-enabled=false",
  "--threads-enabled=false",
  "--bulk-memory-enabled=true",
  "--multi-value-enabled=true",
  "--sign-extension-ops-enabled=true",
  "--saturating-float-to-int-enabled=true",
];
const ALL = [
  "--simd-enabled=true",
  "--reference-types-enabled=true",
  "--exceptions-enabled=true",
  "--tail-call-enabled=true",
  "--bulk-memory-enabled=true",
  "--multi-value-enabled=true",
];
const SMITH = [
  "--ensure-termination",
  "--export-everything=true",
  "--min-types=3",
  "--min-funcs=4",
  "--max-funcs=16",
  "--max-imports=0",
  "--canonicalize-nans=true",
  "--disallow-traps=true",
  "--fuel=20000",
  ...(all ? ALL : CORE),
];
// The straight-line shape: values come back.
const VALUES = ["--allowed-instructions", "numeric,variable,parametric,memory"];
// The same small integers for every call: each parses as any numeric parameter.
const ARGS = ["3", "7", "-2", "100", "0", "1", "65535", "-1", "12", "5", "2", "9"];

const dir = mkdtempSync(join(tmpdir(), "wasmrt-exec-diff-"));
const run = (cli: string, wasm: string, fn: string, args: string[]) => {
  const r = spawnSync(cli, [wasm, fn, ...args], { encoding: "utf8", timeout: 60_000 });
  return { status: r.status, out: r.stdout ?? "", err: r.stderr ?? "", timedOut: r.error !== undefined };
};

let modules = 0;
let calls = 0;
let skipped = 0;
const diffs: string[] = [];
for (let i = 0; i < N && diffs.length === 0; i++) {
  const seed = join(dir, "seed");
  const wasm = join(dir, `m${i}.wasm`);
  writeFileSync(seed, randomBytes(65536));
  const shape = i % 2 === 1 ? VALUES : [];
  const g = spawnSync("wasm-tools", ["smith", seed, "-o", wasm, ...SMITH, ...shape], { encoding: "utf8" });
  if (g.status !== 0) {
    skipped++;
    continue;
  }
  const p = spawnSync("wasm-tools", ["print", wasm], { encoding: "utf8" });
  // A name the printer escaped (`\u{a}`) cannot be passed back as printed: skipped.
  const exports = [...(p.stdout ?? "").matchAll(/\(export "([^"]*)" \(func \d+\)\)/g)]
    .map((m) => m[1])
    .filter((n) => !n.includes("\\"));
  modules++;
  let differed = false;
  for (const fn of exports) {
    // The CLI names a function's parameter count when it is called with the wrong one.
    const probe = run(wasmrt, wasm, fn, ["x", "x", "x", "x", "x", "x", "x", "x", "x", "x", "x", "x", "x"]);
    const n = /takes (\d+) argument/.exec(probe.err);
    if (!n || Number(n[1]) > ARGS.length) {
      skipped++;
      continue;
    }
    const args = ARGS.slice(0, Number(n[1]));
    const now = run(wasmrt, wasm, fn, args);
    const old = run(oracle, wasm, fn, args);
    calls++;
    if (now.timedOut || old.timedOut) {
      if (now.timedOut !== old.timedOut) diffs.push(`${wasm} \`${fn}\`: only one side timed out`);
      continue;
    }
    if (now.status !== old.status || now.out !== old.out || now.err !== old.err) {
      diffs.push(
        `${wasm} \`${fn}\` ${args.join(" ")}\n  this:   rc=${now.status} out=${JSON.stringify(now.out)} err=${JSON.stringify(now.err)}\n` +
          `  oracle: rc=${old.status} out=${JSON.stringify(old.out)} err=${JSON.stringify(old.err)}`,
      );
      differed = true;
      break;
    }
  }
  if (!differed) rmSync(wasm, { force: true });
}

console.log(`exec-diff: ${modules} modules, ${calls} calls compared, ${skipped} skipped, ${diffs.length} differences` +
  (all ? " (all features)" : " (core features)"));
if (diffs.length > 0) {
  for (const d of diffs) console.log(d);
  console.log(`kept in ${dir}`);
  process.exit(1);
}
rmSync(dir, { recursive: true, force: true });
