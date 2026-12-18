// SPDX-License-Identifier: MIT OR Apache-2.0
// W16 item 6: the register machine against the stack machine, on generated modules, in one build.
//
// `wasm-tools smith` generates a valid module that always terminates (`--ensure-termination`), every function
// exported. Each exported function is called with the same arguments twice: with the register machine on, and
// with `WASMRT_NO_REGS` set (every function on the stack loop). Exit status, stdout and stderr must be
// identical: the stack loop is the oracle, and the two must not differ in a result, a trap or its offset.
//
// Two shapes, alternating: every other module is straight-line code (`--allowed-instructions` without control),
// whose calls return values to compare; the rest use every kind, so control flow, calls, traps and their
// offsets are compared (random code with calls mostly recurses to "call stack exhausted", which compares the
// whole backtrace). Traps are disallowed in both (`--disallow-traps`), so a call runs on past its first load.
//
//   bun scripts/regs-diff.ts [modules] [path/to/wasmrt] [--all-features]
//
// By default the generator keeps to what phase 1 lowers (the core, multi-value, sign extension, saturating
// conversions, bulk memory), so most functions run on the register machine; `--all-features` adds SIMD,
// references, exceptions, tail calls and GC, so lowered and stack functions call each other. Needs
// `wasm-tools` on PATH. Exits non-zero on a difference and keeps that module in the scratch directory it names.
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { releaseWasmrt } from "./target-dir.ts";

const argv = process.argv.slice(2);
const all = argv.includes("--all-features");
const pos = argv.filter((a) => !a.startsWith("--"));
const N = Number(pos[0] ?? 200);
const wasmrt = resolve(pos[1] ?? releaseWasmrt());

const PHASE1 = [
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
  ...(all ? ALL : PHASE1),
];
// The straight-line shape: values come back.
const VALUES = ["--allowed-instructions", "numeric,variable,parametric,memory"];
// The same small integers for every call: each parses as any numeric parameter.
const ARGS = ["3", "7", "-2", "100", "0", "1", "65535", "-1", "12", "5", "2", "9"];

const dir = mkdtempSync(join(tmpdir(), "wasmrt-regs-diff-"));
const run = (wasm: string, fn: string, args: string[], off: boolean) => {
  const env = { ...process.env };
  if (off) env.WASMRT_NO_REGS = "1";
  else delete env.WASMRT_NO_REGS;
  const r = spawnSync(wasmrt, [wasm, fn, ...args], { encoding: "utf8", env, timeout: 60_000 });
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
    const probe = run(wasm, fn, ["x", "x", "x", "x", "x", "x", "x", "x", "x", "x", "x", "x", "x"], false);
    const n = /takes (\d+) argument/.exec(probe.err);
    if (!n || Number(n[1]) > ARGS.length) {
      skipped++;
      continue;
    }
    const args = ARGS.slice(0, Number(n[1]));
    const on = run(wasm, fn, args, false);
    const off = run(wasm, fn, args, true);
    calls++;
    if (on.timedOut || off.timedOut) {
      if (on.timedOut !== off.timedOut) diffs.push(`${wasm} \`${fn}\`: only one side timed out`);
      continue;
    }
    if (on.status !== off.status || on.out !== off.out || on.err !== off.err) {
      diffs.push(
        `${wasm} \`${fn}\` ${args.join(" ")}\n  regs:  rc=${on.status} out=${JSON.stringify(on.out)} err=${JSON.stringify(on.err)}\n` +
          `  stack: rc=${off.status} out=${JSON.stringify(off.out)} err=${JSON.stringify(off.err)}`,
      );
      differed = true;
      break;
    }
  }
  if (!differed) rmSync(wasm, { force: true });
}

console.log(`regs-diff: ${modules} modules, ${calls} calls compared, ${skipped} skipped, ${diffs.length} differences` +
  (all ? " (all features)" : " (phase 1's features)"));
if (diffs.length > 0) {
  for (const d of diffs) console.log(d);
  console.log(`kept in ${dir}`);
  process.exit(1);
}
rmSync(dir, { recursive: true, force: true });
