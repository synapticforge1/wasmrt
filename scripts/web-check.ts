// SPDX-License-Identifier: MIT OR Apache-2.0
// web-check.ts — build `wasmrt-web` (W19, experimental) for wasm32-wasip1 and check it in this JS host, and
// optionally in a real browser through its page (`crates/wasmrt-web/js/index.html`).
//
//   bun scripts/web-check.ts [--runner path/to/wasmrt_web.wasm] [--browser path/to/chrome-or-edge]
//
// Without --runner it builds the runner (`cargo build -p wasmrt-web --release --target wasm32-wasip1`). Guests
// are assembled by the release CLI (`wasmrt wat`), which must be built. Checks, each a failure when wrong:
//   - the runner's memory at rest (its 256 KiB stack, `crates/wasmrt-web/build.rs`): at most 384 KiB;
//   - recursion 4,096 deep by `call`, `call_indirect`, a v128 frame, and `call_indirect` with a WASI write at the
//     bottom: each traps "call stack exhausted" at the 512-deep cap, and the runner still answers afterwards
//     (an overrun of its own stack is an out-of-bounds access in the host, after which it does not);
//   - `sum(1e7)` (bench/workloads/sum.wat), linking (`define`), a WASI command's output and argv;
//   - files (W19 step 3): `tests/wasi-fs/fs_guest.rs`, built with rustc for wasm32-wasip1, run on the runner's
//     tree and on the CLI with a host directory as "/", must print the same and leave the same files.
// With --browser: the same `sum`, WASI command and files guest through the page in that browser, headless, served from
// 127.0.0.1 on a free port with a fresh profile; the page posts its output back. Times are reported, not judged.
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { releaseWasmrt, targetDir } from "./target-dir.ts";
import { loadRunner, WasiExit } from "../crates/wasmrt-web/js/wasmrt-web.mjs";

const ROOT = resolve(import.meta.dir, "..");
const argv = process.argv.slice(2);
const opt = (name: string) => {
  const i = argv.indexOf(name);
  return i >= 0 ? argv[i + 1] : undefined;
};

let runnerPath = opt("--runner");
if (!runnerPath) {
  execFileSync("cargo", ["build", "-p", "wasmrt-web", "--release", "--target", "wasm32-wasip1"], { cwd: ROOT, stdio: "inherit" });
  runnerPath = join(targetDir(), "wasm32-wasip1", "release", "wasmrt_web.wasm");
}
const cli = releaseWasmrt();
const dir = mkdtempSync(join(tmpdir(), "wasmrt-web-check-"));
const failures: string[] = [];
const check = (ok: boolean, what: string) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
};

/** Assemble `wat` (text) with the CLI; the binary's bytes. */
function assemble(name: string, wat: string): Uint8Array {
  const src = join(dir, `${name}.wat`);
  const out = join(dir, `${name}.wasm`);
  writeFileSync(src, wat);
  execFileSync(cli, ["wat", src, "-o", out], { stdio: "pipe" });
  return new Uint8Array(readFileSync(out));
}

const DEEP = `(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 16) "deep\\n")
  (type $t (func (param i32) (result i32)))
  (table 2 funcref)
  (elem (i32.const 0) $ri $w)
  (func $r (export "r") (param i32) (result i32)
    (if (result i32) (i32.eqz (local.get 0)) (then (i32.const 0))
      (else (i32.add (i32.const 1) (call $r (i32.sub (local.get 0) (i32.const 1)))))))
  (func $ri (export "ri") (param i32) (result i32)
    (if (result i32) (i32.eqz (local.get 0)) (then (i32.const 0))
      (else (i32.add (i32.const 1)
        (call_indirect (type $t) (i32.sub (local.get 0) (i32.const 1)) (i32.const 0))))))
  (func $rv (export "rv") (param i32) (result i32) (local v128 v128 i64 i64 f64 f64 i32 i32 i32 i32)
    (local.set 1 (i32x4.splat (local.get 0)))
    (if (result i32) (i32.eqz (local.get 0)) (then (i32.const 0))
      (else (i32.add (i32x4.extract_lane 0 (local.get 1)) (call $rv (i32.sub (local.get 0) (i32.const 1)))))))
  (func $w (export "w") (param i32) (result i32)
    (if (result i32) (i32.eqz (local.get 0))
      (then
        (i32.store (i32.const 0) (i32.const 16))
        (i32.store (i32.const 4) (i32.const 5))
        (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
        (i32.const 0))
      (else (i32.add (i32.const 1)
        (call_indirect (type $t) (i32.sub (local.get 0) (i32.const 1)) (i32.const 1)))))))`;

const LIB = `(module (func (export "double") (param i32) (result i32) (i32.mul (local.get 0) (i32.const 2))))`;
const USER = `(module (import "lib" "double" (func $d (param i32) (result i32)))
  (func (export "go") (param i32) (result i32) (call $d (local.get 0))))`;
// Prints "hello" and its argument count (one digit), then exits 3.
const HELLO = `(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "args_sizes_get" (func $sizes (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (data (i32.const 32) "hello ?\\n")
  (func (export "_start")
    (drop (call $sizes (i32.const 64) (i32.const 68)))
    (i32.store8 (i32.const 38) (i32.add (i32.const 48) (i32.load (i32.const 64))))
    (i32.store (i32.const 0) (i32.const 32))
    (i32.store (i32.const 4) (i32.const 8))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))
    (call $exit (i32.const 3))))`;

const runnerBytes = readFileSync(runnerPath);
let r = await loadRunner(runnerBytes);
console.log(`runner ${runnerPath}: ${runnerBytes.length} B`);
const rest = r.memoryBytes();
check(rest <= 384 * 1024, `memory at rest ${rest / 1024} KiB (at most 384)`);

// Recursion past the cap, every shape: a clean trap, and the runner still sound.
const deep = r.instantiate(assemble("deep", DEEP), { wasi: true });
for (const fn of ["r", "ri", "rv", "w"]) {
  let msg = "returned";
  try {
    r.call(deep, fn, [4096]);
  } catch (e) {
    msg = (e as Error).message;
  }
  check(msg === "trap: call stack exhausted", `${fn}(4096) traps at the call cap (${msg})`);
  let after = "";
  try {
    after = String(r.call(deep, "r", [10])[0]);
  } catch (e) {
    after = (e as Error).message;
  }
  check(after === "10", `the runner answers after ${fn}(4096) (r(10) = ${after})`);
}
try {
  r.reset();
} catch {
  r = await loadRunner(runnerBytes); // an overrun left it unusable: the remaining checks get a fresh one
}

const sumWasm = assemble("sum", readFileSync(join(ROOT, "bench", "workloads", "sum.wat"), "utf8"));
const hs = r.instantiate(sumWasm);
const t = performance.now();
const got = r.call(hs, "sum", [10_000_000])[0];
const ms = performance.now() - t;
check(got === 49999995000000n, `sum(1e7) = ${got} (${ms.toFixed(0)} ms in this host)`);
r.reset();

const lib = r.instantiate(assemble("lib", LIB));
r.define(lib, "lib");
const user = r.instantiate(assemble("user", USER));
check(r.call(user, "go", [21])[0] === 42n, "linking: go(21) = 42 through `lib`");
r.reset();

const helloWasm = assemble("hello", HELLO);
r.wasi.clear();
const hh = r.instantiate(helloWasm, { wasi: true, args: ["hello", "a", "b"] });
let code = -1;
try {
  r.call(hh, "_start");
} catch (e) {
  if (e instanceof WasiExit) code = e.code;
  else throw e;
}
const text = r.wasi.text(1);
check(text === "hello 3\n" && code === 3, `WASI command: ${JSON.stringify(text)}, exit ${code}`);

// Files (W19 step 3, phase 1): the runner's tree is every WASI guest's "/". A Rust guest built fresh here, using
// std::fs through wasi-libc, runs on that tree and on the CLI with a host directory as "/": the same output and
// the same files left behind, so the virtual tree answers a real program as a host directory does.
const fsGuest = join(dir, "fs_guest.wasm");
execFileSync("rustc", ["--target", "wasm32-wasip1", "--edition", "2024", "-C", "opt-level=s",
  join(ROOT, "tests", "wasi-fs", "fs_guest.rs"), "-o", fsGuest], { stdio: "inherit", env: { ...process.env, RUSTUP_AUTO_INSTALL: "0" } });
const seed: [string, string][] = [["in/data.txt", "hello"], ["in/more.txt", "x"]];
for (const [p, d] of seed) r.fs.put(p, d);
r.wasi.clear();
const fh = r.instantiate(new Uint8Array(readFileSync(fsGuest)), { wasi: true, args: ["fs_guest"] });
try {
  r.call(fh, "_start");
} catch (e) {
  if (!(e instanceof WasiExit && e.code === 0)) throw e;
}
const inRunner = r.wasi.text(1);
const runnerFiles = r.fs.list().filter((e) => !e.dir).map((e) => `${e.path}=${JSON.stringify(r.fs.text(e.path))}`).sort();
const hostRoot = join(dir, "fs-root");
for (const [p, d] of seed) {
  mkdirSync(join(hostRoot, p, ".."), { recursive: true });
  writeFileSync(join(hostRoot, p), d);
}
const onCli = execFileSync(cli, ["wasi", "--dir", `${hostRoot.replaceAll("\\", "/")}:/`, fsGuest], { encoding: "utf8" });
const hostFiles = (readdirSync(hostRoot, { recursive: true }) as string[])
  .map((p) => p.replaceAll("\\", "/"))
  .filter((p) => statSync(join(hostRoot, p)).isFile())
  .map((p) => `${p}=${JSON.stringify(readFileSync(join(hostRoot, p), "utf8"))}`)
  .sort();
check(inRunner.includes('read relative: "hello"') && inRunner.includes("removed is gone: true"),
  `files: the guest ran on the tree: ${JSON.stringify(inRunner)}`);
check(inRunner === onCli, `files: the same output as the CLI on a host directory\n  runner: ${JSON.stringify(inRunner)}\n  cli:    ${JSON.stringify(onCli)}`);
check(runnerFiles.join("|") === hostFiles.join("|"), `files: the same files left: ${runnerFiles.join(" ")} / ${hostFiles.join(" ")}`);
check(runnerFiles.length === 3, `files: three left (data.txt, result.txt, log.txt): ${runnerFiles.join(" ")}`);
for (const e of r.fs.list().reverse()) r.fs.remove(e.path);
check(r.fs.list().length === 0, "files: the host empties the tree");
r.reset();

// The page, in a real browser.
const browser = opt("--browser");
if (browser) {
  const js = join(ROOT, "crates", "wasmrt-web", "js");
  const files: Record<string, [string, Uint8Array | Buffer]> = {
    "/index.html": ["text/html", readFileSync(join(js, "index.html"))],
    "/wasmrt-web.mjs": ["text/javascript", readFileSync(join(js, "wasmrt-web.mjs"))],
    "/wasmrt_web.wasm": ["application/wasm", runnerBytes],
    "/sum.wasm": ["application/wasm", sumWasm],
    "/hello.wasm": ["application/wasm", helloWasm],
    "/fs_guest.wasm": ["application/wasm", readFileSync(fsGuest)],
    "/data.txt": ["text/plain", Buffer.from("hello")],
    "/more.txt": ["text/plain", Buffer.from("x")],
  };
  const reports = new Map<string, (s: string) => void>();
  const server = createServer((req, res) => {
    const path = (req.url ?? "/").split("?")[0];
    if (req.method === "POST" && reports.has(path)) {
      let body = "";
      req.on("data", (c) => (body += c));
      req.on("end", () => {
        res.end();
        reports.get(path)?.(body);
      });
      return;
    }
    const f = files[path];
    res.writeHead(f ? 200 : 404, f ? { "content-type": f[0] } : {});
    res.end(f ? f[1] : "");
  });
  await new Promise<void>((ok) => server.listen(0, "127.0.0.1", ok));
  const port = (server.address() as { port: number }).port;
  const page = async (name: string, query: string): Promise<string> => {
    const profile = mkdtempSync(join(tmpdir(), "wasmrt-web-browser-"));
    const result = new Promise<string>((ok) => reports.set(`/report-${name}`, ok));
    const url = `http://127.0.0.1:${port}/index.html?${query}&report=/report-${name}`;
    const b = spawn(browser, ["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
      `--user-data-dir=${profile}`, url], { stdio: "ignore" });
    const timeout = new Promise<string>((ok) => setTimeout(() => ok("(no report in 60 s)"), 60_000));
    const out = await Promise.race([result, timeout]);
    b.kill();
    await new Promise((ok) => setTimeout(ok, 500));
    rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    return out;
  };
  const s = await page("sum", "guest=/sum.wasm&invoke=sum&args=10000000");
  check(s.startsWith("49999995000000\n"), `browser: sum(1e7) ${JSON.stringify(s)}`);
  const h = await page("hello", "guest=/hello.wasm&wasi=1&args=a,b");
  check(h.startsWith("hello 3\n[exit 3]"), `browser: WASI command ${JSON.stringify(h)}`);
  const f = await page("files", "guest=/fs_guest.wasm&wasi=1&file=in/data.txt=/data.txt&file=in/more.txt=/more.txt"
    + "&show=out/result.txt&show=out/log.txt");
  check(f.startsWith(inRunner + "[exit 0]"), `browser: the files guest prints as in Bun ${JSON.stringify(f)}`);
  check(f.includes("[files] in/ in/data.txt (5) out/ out/log.txt (8) out/result.txt (10)")
    && f.includes('[out/result.txt] "5 bytes in"') && f.includes('[out/log.txt] "one\\ntwo\\n"'),
    `browser: the files it left ${JSON.stringify(f)}`);
  server.close();
}

rmSync(dir, { recursive: true, force: true });
if (failures.length > 0) {
  console.log(`web-check: FAILED — ${failures.length} check(s)`);
  process.exit(1);
}
console.log("web-check: PASSED");
