#!/usr/bin/env bun
// c-gate.ts — build the wasmrt static library and run the two C-ABI gates.
//
// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Jon Marcum
//
//   tests/abi_symbols.c  — link completeness: every function `wasmrt.h` DECLARES must be
//                          EXPORTED. Taking a symbol's address forces the linker to resolve
//                          it, so a header/library mismatch fails the build.
//   tests/c_smoke.c      — behaviour: compile -> link a host import -> instantiate -> call
//                          -> memory -> global -> trap, driven from real C.
//
// Both compile against the SHIPPED header, so they also prove `wasmrt.h` is valid C — which
// no Rust test can.
//
//   bun scripts/c-gate.ts [--release]
//
// ⚠️ This host has no `cc` on PATH: set CC=gcc.
//
// 🔻 Ported from `c-gate.sh` (2026-09-19, the TypeScript scripting rule).
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import process from "node:process";
import { targetDir } from "./target-dir.ts";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const release = process.argv.includes("--release");
const profileDir = release ? "release" : "debug";
const cargoFlags = release ? ["--release"] : [];
const CC = process.env.CC ?? "cc";
const include = join(repo, "crates", "wasmrt-capi", "include");
const out = mkdtempSync(join(tmpdir(), "wasmrt-c-gate-"));

const run = (cmd: string, args: string[]) =>
  spawnSync(cmd, args, { cwd: repo, stdio: "inherit" }).status ?? 1;

// A failure THROWS this, so the `finally` below removes the scratch folder: `process.exit` inside
// the `try` skipped the `finally`, and each failed run left a `wasmrt-c-gate-*` folder in the
// system temp folder (found 2026-12-04, three of them; review note N2).
class GateFailed extends Error {}

try {
  console.log("== building the static library ==");
  if (run("cargo", ["build", "-p", "wasmrt-capi", ...cargoFlags]) !== 0) throw new GateFailed();

  // A Rust staticlib is named differently per toolchain; take whichever is there.
  // ⚠️ In cargo's REAL target directory, not `<repo>/target`: on a host that builds elsewhere the
  // build above writes the fresh library there, and `<repo>/target` can hold a STALE one that this
  // gate would link instead (found 2026-10-23; see `target-dir.ts`).
  const tdir = targetDir();
  const lib = [
    join(tdir, profileDir, "libwasmrt_capi.a"),
    join(tdir, profileDir, "wasmrt_capi.lib"),
  ].find(existsSync);
  if (!lib) {
    console.error(`no static library found under ${join(tdir, profileDir)}`);
    throw new GateFailed();
  }
  console.log(`   using ${lib}`);

  // A Rust staticlib does not carry its own system dependencies; the host libc and friends
  // must be named explicitly at link time.
  //
  // 🔒 **rustc is asked, not remembered** (2026-10-23). The list below was hand-kept and fell
  // behind the toolchain: today's `std` locks through `WaitOnAddress` / `WakeByAddressSingle`
  // (`-lsynchronization`) and needs `-ldbghelp`, neither listed, so the FRESH library did not link.
  // The gate kept passing only while a stale library from an older toolchain sat in
  // `<repo>/target`, which is where it used to look. `--print native-static-libs` is the compiler's
  // own answer; the old entries stay as a union so nothing that linked before stops linking.
  const known = process.platform === "win32"
    ? ["-lws2_32", "-lbcrypt", "-luserenv", "-lntdll", "-lole32", "-loleaut32", "-ladvapi32"]
    : process.platform === "darwin"
    ? ["-framework", "CoreFoundation", "-framework", "Security"]
    : ["-lpthread", "-ldl", "-lm"];
  const printed = spawnSync(
    "cargo",
    ["rustc", "-q", "-p", "wasmrt-capi", ...cargoFlags, "--crate-type", "staticlib", "--", "--print", "native-static-libs"],
    { cwd: repo, encoding: "utf8" },
  );
  const note = /native-static-libs:\s*(.*)/.exec(`${printed.stdout ?? ""}${printed.stderr ?? ""}`);
  if (!note) {
    console.error("rustc did not report native-static-libs — cannot know what to link");
    throw new GateFailed();
  }
  const reported = note[1].trim().split(/\s+/).filter(Boolean);
  const syslibs = [...known, ...reported.filter((l) => !known.includes(l))];
  console.log(`   system libraries (rustc reports: ${reported.join(" ")})`);

  let failed = false;
  for (const gate of ["abi_symbols", "c_smoke"]) {
    console.log(`== ${gate} ==`);
    const exe = join(out, gate);
    const build = run(CC, [
      "-std=c11", "-Wall", "-Wextra", "-Werror", `-I${include}`,
      join(repo, "tests", `${gate}.c`), lib, ...syslibs, "-o", exe,
    ]);
    if (build !== 0) {
      console.error("   BUILD FAILED");
      failed = true;
      continue;
    }
    if (run(exe, []) !== 0) {
      console.error("   RUN FAILED");
      failed = true;
    }
  }

  if (failed) {
    console.error("C-ABI gate: FAILED");
    throw new GateFailed();
  }
  console.log("C-ABI gate: PASSED");
} catch (e) {
  if (!(e instanceof GateFailed)) throw e;
  process.exitCode = 1;
} finally {
  rmSync(out, { recursive: true, force: true });
}
