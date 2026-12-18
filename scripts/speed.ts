// SPDX-License-Identifier: MIT OR Apache-2.0
// speed.ts — time WebAssembly workloads under several engines: process CPU time and peak memory, best of N
// interleaved rounds (the method of cmem/design-w16-interpreter-speed.md §1; vision.md: a machine with variable
// frequency and background load is judged by the minimum, never one run).
//
//   bun scripts/speed.ts --engine new=<wasmrt> --engine old=<another wasmrt> [--wasmtime]
//                        [--wasmtime-path P] [--rounds 9] [--only sum,fib] [--json out.json]
//
// An engine is `name=path` to a wasmrt CLI, or `--wasmtime` (the `wasmtime` on PATH, a package manager's shim
// resolved to the program it names; `--wasmtime-path` names one; run with `-C cache=n`). The workloads
// are bench/workloads/: the .wat ones are assembled by the first wasmrt engine (`wasmrt wat`), the .rs ones are
// built for wasm32-wasip1 at opt-level 3 by the pinned toolchain into a scratch directory. Every run's output is
// compared with the workload's expected output, so a fast wrong answer is a failure, not a result.
//
// CPU time on Windows comes from one PowerShell runner per measurement (Bun reports no child resource usage
// there); elsewhere from Bun's `resourceUsage`. Wall time is not reported: it is noise on this kind of machine.

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";

type Engine = { name: string; kind: "wasmrt" | "wasmtime"; path: string };
type Workload = {
  name: string;
  src: string; // file in bench/workloads
  export?: string; // an export call; absent for a WASI command
  args?: string[];
  expect: string;
};

const ROOT = resolve(import.meta.dir, "..");
const WL = join(ROOT, "bench", "workloads");

const WORKLOADS: Workload[] = [
  { name: "sum(5e7)", src: "sum.wat", export: "sum", args: ["50000000"], expect: "1249999975000000" },
  { name: "ldst(5e7)", src: "loadstore.wat", export: "ldst", args: ["50000000"], expect: "1283106752" },
  { name: "fib(30)", src: "fib.wat", export: "fib", args: ["30"], expect: "832040" },
  { name: "rust fib(27)", src: "fib.rs", expect: "196418" },
  { name: "rust work", src: "work.rs", expect: "3 999999 1000 138036" },
];

function argList(name: string): string[] {
  const out: string[] = [];
  for (let i = 2; i < process.argv.length; i++) if (process.argv[i] === name && i + 1 < process.argv.length) out.push(process.argv[++i]);
  return out;
}
const flag = (name: string) => process.argv.includes(name);

const engines: Engine[] = argList("--engine").map((s) => {
  const eq = s.indexOf("=");
  if (eq < 1) throw new Error(`--engine ${s}: expected name=path`);
  return { name: s.slice(0, eq), kind: "wasmrt", path: s.slice(eq + 1) };
});
/**
 * The wasmtime executable to time: `--wasmtime-path P` if given, else the `wasmtime` on PATH. A package manager's
 * shim (scoop's `wasmtime.exe` beside a `wasmtime.shim` naming the real program) is resolved to its target, so the
 * shim's own process is not timed with the engine (W20).
 */
function wasmtimePath(): string {
  const given = argList("--wasmtime-path")[0];
  const found = given ?? Bun.which("wasmtime");
  if (!found) throw new Error("--wasmtime: no wasmtime on PATH; give --wasmtime-path");
  const shim = found.replace(/(\.exe)?$/i, ".shim");
  if (existsSync(shim)) {
    const m = /^\s*path\s*=\s*"?([^"\r\n]+)"?/m.exec(readFileSync(shim, "utf8"));
    if (!m || !existsSync(m[1])) throw new Error(`${shim}: no target program named in it`);
    return m[1];
  }
  return found;
}
if (flag("--wasmtime") || argList("--wasmtime-path").length) {
  engines.push({ name: "wasmtime", kind: "wasmtime", path: wasmtimePath() });
}
if (engines.length === 0) throw new Error("no engine: give --engine name=path and/or --wasmtime");
const rounds = Number(argList("--rounds")[0] ?? "9");
const only = argList("--only")[0]?.split(",");
const firstWasmrt = engines.find((e) => e.kind === "wasmrt")?.path;

const scratch = join(tmpdir(), "wasmrt-speed");
mkdirSync(scratch, { recursive: true });

/** The workload as a .wasm in the scratch directory. */
function build(w: Workload): string {
  const out = join(scratch, w.src.replace(/\.(wat|rs)$/, ".wasm"));
  const src = join(WL, w.src);
  let r;
  if (w.src.endsWith(".wat")) {
    if (!firstWasmrt) throw new Error("a .wat workload needs a wasmrt engine to assemble it");
    r = spawnSync(firstWasmrt, ["wat", src, "-o", out], { encoding: "utf8" });
  } else {
    r = spawnSync("rustc", ["--edition", "2021", "-C", "opt-level=3", "-C", "debuginfo=0", "-C", "strip=symbols",
      "--target", "wasm32-wasip1", src, "-o", out], { encoding: "utf8", cwd: ROOT, env: { ...process.env, RUSTUP_AUTO_INSTALL: "0" } });
  }
  if (r.status !== 0 || !existsSync(out)) throw new Error(`building ${w.src} failed: ${r.stderr}`);
  return out;
}

function command(e: Engine, w: Workload, wasm: string): string[] {
  if (e.kind === "wasmrt") return [e.path, "--yes", wasm, ...(w.export ? [w.export, ...(w.args ?? [])] : [])];
  return [e.path, "run", "-C", "cache=n", ...(w.export ? ["--invoke", w.export] : []), wasm, ...(w.args ?? [])];
}

type Sample = { cpuMs: number; peakKiB: number; out: string };

const PS_RUNNER = `
$exe = $args[0]; $rest = $args[1..($args.Length - 1)]
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $exe
$psi.Arguments = ($rest | ForEach-Object { if ($_ -match '\\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
$psi.UseShellExecute = $false; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
$p = [System.Diagnostics.Process]::Start($psi)
$o = $p.StandardOutput.ReadToEndAsync(); $e = $p.StandardError.ReadToEndAsync()
$peak = 0
while (-not $p.WaitForExit(5)) { try { $p.Refresh(); if ($p.PeakWorkingSet64 -gt $peak) { $peak = $p.PeakWorkingSet64 } } catch {} }
$p.WaitForExit()
try { if ($p.PeakWorkingSet64 -gt $peak) { $peak = $p.PeakWorkingSet64 } } catch {}
[Console]::Out.Write((@{ cpu = $p.TotalProcessorTime.TotalMilliseconds; peak = $peak; out = $o.Result; err = $e.Result; code = $p.ExitCode } | ConvertTo-Json -Compress))
`;

// `-Command` does not hand trailing arguments to the script as `$args`; `-File` does.
const psFile = join(scratch, "measure.ps1");
if (process.platform === "win32") writeFileSync(psFile, PS_RUNNER);

function measure(cmd: string[]): Sample {
  if (process.platform === "win32") {
    const r = spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", psFile, ...cmd], { encoding: "utf8" });
    let j;
    try {
      j = JSON.parse(r.stdout);
    } catch {
      throw new Error(`${cmd.join(" ")}: the measuring runner printed ${JSON.stringify(r.stdout)} ${r.stderr}`);
    }
    if (j.code !== 0) throw new Error(`${cmd.join(" ")}: exit ${j.code}: ${j.err}`);
    return { cpuMs: j.cpu, peakKiB: Math.round(j.peak / 1024), out: String(j.out).trim() };
  }
  const r = Bun.spawnSync(cmd);
  if (r.exitCode !== 0) throw new Error(`${cmd.join(" ")}: exit ${r.exitCode}: ${r.stderr}`);
  const u = r.resourceUsage;
  return { cpuMs: Number(u.cpuTime.total) / 1000, peakKiB: Math.round(Number(u.maxRSS) / 1024), out: r.stdout.toString().trim() };
}

const results: Record<string, Record<string, { min: number; median: number; peakKiB: number }>> = {};
for (const w of WORKLOADS) {
  if (only && !only.some((o) => w.name.startsWith(o) || w.src.startsWith(o))) continue;
  const wasm = build(w);
  const samples: Record<string, Sample[]> = {};
  for (let r = 0; r < rounds; r++) {
    // Interleaved, and the order rotated each round, so a drift in the machine lands on every engine alike.
    const order = engines.map((_, i) => engines[(i + r) % engines.length]);
    for (const e of order) {
      const s = measure(command(e, w, wasm));
      if (s.out !== w.expect) throw new Error(`${e.name} ${w.name}: printed ${JSON.stringify(s.out)}, expected ${JSON.stringify(w.expect)}`);
      (samples[e.name] ??= []).push(s);
    }
  }
  results[w.name] = {};
  for (const e of engines) {
    const cpu = samples[e.name].map((s) => s.cpuMs).sort((a, b) => a - b);
    results[w.name][e.name] = {
      min: Math.round(cpu[0]),
      median: Math.round(cpu[Math.floor(cpu.length / 2)]),
      peakKiB: Math.max(...samples[e.name].map((s) => s.peakKiB)),
    };
  }
  const base = results[w.name][engines[0].name].min;
  const row = engines.map((e) => {
    const x = results[w.name][e.name];
    // Windows reports CPU time in ~15.6 ms ticks: a run under one tick reads 0, and no ratio is drawn from it.
    const ratio = e === engines[0] ? "" : base > 0 ? ` (${(x.min / base).toFixed(2)}x)` : " (n/a: under one clock tick)";
    return `${e.name} ${x.min} ms min / ${x.median} med, ${x.peakKiB} KiB${ratio}`;
  });
  console.log(`${w.name.padEnd(14)} ${row.join(" | ")}`);
}
const json = argList("--json")[0];
if (json) writeFileSync(json, JSON.stringify({ rounds, engines, results }, null, 2));
// Scratch space is cleaned by whoever made it (letter H43).
rmSync(scratch, { recursive: true, force: true });
