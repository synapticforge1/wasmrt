// SPDX-License-Identifier: MIT OR Apache-2.0
// binary-paths.ts — the built CLI and C-ABI library name no path of this machine (review note P1 of 5.0.0; owner,
// 2026-12-04: "fix the paths issue unless it is just relative and not specific"). std's panic locations must read
// `/rustc/<commit>/library/...`, not the local rust-src copy under the home directory; `.cargo/config.toml`'s
// `-Z translate-remapped-path-to-local-path=no` does that, and this gate refuses a build where it no longer holds.
//
//   bun scripts/binary-paths.ts     after `cargo build --workspace --release` (the gate runs it there)
//
// It reads the binaries' bytes for this machine's home directory (either slash, any case) and for a local
// rust-src path (`rustlib/src/rust` in either slash). It prints counts and the binary's name only — never the
// matched text, which is the private fact it looks for.
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import process from "node:process";

const repo = join(import.meta.dirname!, "..");

/** The places in `bytes` (read as latin1) that name `home` or a local rust-src copy. */
export function localPaths(bytes: Buffer, home: string): number {
  const text = bytes.toString("latin1").toLowerCase();
  const needles = new Set<string>();
  const h = home.toLowerCase();
  if (h.length > 3) {
    needles.add(h.replace(/\//g, "\\"));
    needles.add(h.replace(/\\/g, "/"));
  }
  needles.add("rustlib/src/rust");
  needles.add("rustlib\\src\\rust");
  let n = 0;
  for (const needle of needles) {
    for (let i = text.indexOf(needle); i >= 0; i = text.indexOf(needle, i + 1)) n++;
  }
  return n;
}

if (import.meta.main) {
  const meta = spawnSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: repo, encoding: "utf8" });
  const target = meta.status === 0 ? (JSON.parse(meta.stdout).target_directory as string) : join(repo, "target");
  const win = process.platform === "win32";
  const files = win ? ["wasmrt.exe", "wasmrt_capi.dll"] : ["wasmrt", "libwasmrt_capi.so"];
  let bad = 0;
  for (const f of files) {
    const p = join(target, "release", f);
    if (!existsSync(p)) {
      console.error(`binary-paths: release/${f} is missing — build with \`cargo build --workspace --release\` first`);
      process.exit(1);
    }
    const n = localPaths(readFileSync(p), homedir());
    if (n) console.error(`binary-paths: release/${f} names a path of this machine ${n} time(s) (the home directory or a local rust-src copy)`);
    bad += n;
  }
  if (bad) {
    console.error("binary-paths: FAILED — is `-Z translate-remapped-path-to-local-path=no` still in .cargo/config.toml for this target, and RUSTFLAGS unset?");
    process.exit(1);
  }
  console.log(`binary-paths: PASSED — ${files.join(", ")} name no path of this machine`);
}
