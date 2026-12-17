// SPDX-License-Identifier: MIT OR Apache-2.0
// release.ts — release the bumped version: check everything, then push `main` ONLY (workspace letter
// H33, slot U4; 🔒 the owner's order, 2026-11-10: "CI to check first, then push the tag, and then
// create the release page from the tag, then publish the package to the registry").
//
//   bun scripts/bump.ts <patch|minor|major>   first: the floor, then the `bump to vX.Y.Z` commit
//   bun scripts/release.ts                    then: the guards, the cold gate, ONE push of `main`
//   bun scripts/release.ts --dry-run          every guard and the gate, nothing pushed
//
// It makes and pushes NO tag, ever (no `git tag`, no `-f`): for an untagged version, the `release`
// workflow (which tests nothing — H37 (e): CI only publishes) tags the pushed commit, makes the Release page
// from the tag, then publishes the three crates to crates.io through trusted publishing and reads
// them back (`.github/workflows/release.yml`). A published tag never moves.
//
// Guards, each refusing with nothing pushed:
//   - the tree is clean (untracked files count);
//   - on `main`; HEAD = `origin/main` (just fetched) + exactly one commit, `bump to vX.Y.Z`, changing
//     only Cargo.toml and Cargo.lock, with X.Y.Z = Cargo.toml's version (U2: the release notes are
//     already merged and pushed; the bump is its own commit);
//   - the tag `vX.Y.Z` absent here and on `origin`;
//   - crates.io lists X.Y.Z for none of the three crates (read from each crate's version LIST);
//   - the cold gate: `bun scripts/gate.ts --release` — the ONLY run of the gate a release gets (CI
//     repeats none of it), which includes the CHANGELOG section and cmem/release.md's entry with their
//     Tested on lines, and the review set's result (`review-gate.ts`, H37 (d)).
// Then `git push origin main` (never forced) and a read-back: `origin/main` = HEAD, still no tag.
//
// Adapted from universalWasmLoader-rs `scripts/release.ts` (read 2026-11-12). `node:` builtins and
// `fetch` only.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";

const repo = join(import.meta.dirname!, "..");
const CRATES = ["wasmrt-core", "wasmrt-capi", "wasmrt"];
const UA = "wasmrt release script (https://github.com/synapticforge1/wasmrt)";

function fail(msg: string, code = 1): never {
  console.error(`release: ${msg} — nothing pushed`);
  process.exit(code);
}

let dryRun = false;
for (const arg of process.argv.slice(2)) {
  if (arg === "--dry-run" || arg === "-n") dryRun = true;
  else fail(`unknown argument "${arg}" — use --dry-run or nothing`, 2);
}

// Every subprocess has a time limit (review H2, 2026-11-19): a stalled remote or a credential
// prompt ends as a named error, not a hang. `spawnSync` reports a timeout as status null + `error`.
const GIT_MS = 120_000; // fetch, ls-remote and the local git calls
const PUSH_MS = 600_000;
const GATE_MS = 3_600_000; // the full local gate, every suite included
function run(cmd: string, args: string[], timeout = GIT_MS) {
  const r = spawnSync(cmd, args, { cwd: repo, encoding: "utf8", maxBuffer: 1 << 26, timeout });
  const why = r.error ? `${r.error.message}${(r.error as { code?: string }).code === "ETIMEDOUT" ? ` (time limit ${timeout / 1000} s)` : ""}\n` : "";
  return { status: r.status, stdout: r.stdout ?? "", stderr: why + (r.stderr ?? "") };
}
function git(...args: string[]): string {
  const r = run("git", args);
  if (r.status !== 0) fail(`git ${args.join(" ")} failed:\n${r.stderr.trim()}`);
  return r.stdout.trim();
}

// ── the tree and the branch ──
const dirty = git("status", "--porcelain", "--untracked-files=all");
if (dirty) fail(`the tree is not clean (untracked files count):\n${dirty}`);
const branch = git("rev-parse", "--abbrev-ref", "HEAD");
if (branch !== "main") fail(`on "${branch}", not main — merge first, then release from main`);

const m = /\[workspace\.package\][^[]*?\nversion\s*=\s*"(\d+\.\d+\.\d+)"/.exec(readFileSync(join(repo, "Cargo.toml"), "utf8"));
if (!m) fail("no X.Y.Z [workspace.package] version in Cargo.toml");
const version = m[1];
const tag = `v${version}`;
git("fetch", "-q", "origin", "main");
const upstream = git("rev-parse", "origin/main");
const head = git("rev-parse", "HEAD");
const ahead = git("rev-list", "--count", `${upstream}..HEAD`);
const behind = git("rev-list", "--count", `HEAD..${upstream}`);
if (behind !== "0") fail(`main is ${behind} commit(s) behind origin/main — pull first`);
if (ahead !== "1") fail(`main must be origin/main + exactly the bump commit; it is ${ahead} ahead (push the release notes first: U2)`);
const subject = git("log", "-1", "--format=%s", "HEAD");
if (subject !== `bump to ${tag}`) fail(`the commit on top is "${subject}", not "bump to ${tag}" (run bun scripts/bump.ts <level>)`);
const files = git("show", "--name-only", "--format=", "HEAD").split(/\r?\n/).filter(Boolean).sort();
if (files.join(",") !== "Cargo.lock,Cargo.toml") fail(`the bump commit changes ${files.join(", ")}, not only Cargo.toml + Cargo.lock`);
// …and in those two files, ONLY the version moves (review round 1: a name check let any edit of
// Cargo.toml — a dependency, a [patch], a profile — ride in unreviewed). Each changed line must be a
// line that was there before with the old version replaced by the new one: Cargo.toml's
// [workspace.package] version and the wasmrt-core pin; Cargo.lock's workspace packages.
const prevVersion = /\[workspace\.package\][^[]*?\nversion\s*=\s*"(\d+\.\d+\.\d+)"/.exec(git("show", "HEAD~1:Cargo.toml"))?.[1];
if (!prevVersion) fail("cannot read the version Cargo.toml had before the bump commit");
// WHICH lines (review round 2: a shape test let any line holding the old version through): in
// Cargo.toml, exactly the [workspace.package] `version = "…"` line and the `wasmrt-core = { path … }`
// pin; in Cargo.lock, exactly the `version = "…"` lines of the workspace's packages, which share the version:
// the three published crates and `wasmrt-web` (unpublished; the 5.1.0 release found it missing here). The diff is
// git's own (no external diff, no textconv), with the full hunk context of each lock entry.
const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const LOCK_PACKAGES = ["wasmrt", "wasmrt-capi", "wasmrt-core", "wasmrt-web"];
// The list is checked against the workspace itself (the 2026-12-17 review's H1: a hand-typed list let a new
// package repeat R1 unnoticed): cargo's members of the clean tree, which is HEAD, must be exactly these,
// each at the new version. Offline and locked: it reads the tree, it fetches and resolves nothing.
{
  const r = run("cargo", ["metadata", "--no-deps", "--format-version", "1", "--locked", "--offline"]);
  if (r.status !== 0) fail(`cargo metadata failed:\n${r.stderr.trim()}`);
  const meta = JSON.parse(r.stdout) as { packages: { id: string; name: string; version: string }[]; workspace_members: string[] };
  const members = meta.packages.filter((p) => meta.workspace_members.includes(p.id));
  const names = members.map((p) => p.name).sort();
  if (names.join(",") !== [...LOCK_PACKAGES].sort().join(",")) {
    fail(`the workspace's packages [${names.join(", ")}] differ from release.ts's LOCK_PACKAGES [${LOCK_PACKAGES.join(", ")}]: update the list`);
  }
  const stale = members.filter((p) => p.version !== version);
  if (stale.length) fail(`not at ${version}: ${stale.map((p) => `${p.name} ${p.version}`).join(", ")}`);
}
const SHAPES: Record<string, RegExp[]> = {
  "Cargo.toml": [/^version = "VER"$/, /^wasmrt-core = \{ path = "crates\/wasmrt-core", version = "VER" \}$/],
  "Cargo.lock": [/^version = "VER"$/],
};
for (const [file, want] of [["Cargo.toml", 2], ["Cargo.lock", LOCK_PACKAGES.length]] as const) {
  // Explicit prefixes (review round 3: `diff.noprefix` / `diff.srcPrefix` made a correct bump's file
  // headers read as changed lines), and everything before the first hunk is header, whatever it says.
  const diff = git("diff", "--no-color", "--no-ext-diff", "--no-textconv", "--src-prefix=a/", "--dst-prefix=b/", "-U1", "HEAD~1", "HEAD", "--", file).split(/\r?\n/);
  const firstHunk = diff.findIndex((l) => l.startsWith("@@ "));
  const body = (firstHunk < 0 ? [] : diff.slice(firstHunk)).filter((l) => !l.startsWith("@@ "));
  const removed = body.filter((l) => l.startsWith("-")).map((l) => l.slice(1));
  const added = body.filter((l) => l.startsWith("+")).map((l) => l.slice(1));
  const shape = (v: string) => SHAPES[file].map((r) => new RegExp(r.source.replace("VER", esc(v))));
  const okLine = (l: string, v: string) => shape(v).some((r) => r.test(l));
  let ok = removed.length === want && added.length === want &&
    removed.every((l) => okLine(l, prevVersion)) && added.every((l) => okLine(l, version)) &&
    removed.map((l) => l.replace(`"${prevVersion}"`, `"${version}"`)).join("\n") === added.join("\n");
  if (ok && file === "Cargo.lock") {
    // Each changed lock line must sit right after `name = "<one of the workspace packages>"`.
    const names = diff.filter((_, i) => diff[i + 1]?.startsWith("-version = ")).map((l) => /^ name = "([\w-]+)"$/.exec(l)?.[1]);
    ok = names.length === LOCK_PACKAGES.length && LOCK_PACKAGES.every((n) => names.includes(n));
  }
  if (!ok) {
    fail(`the bump commit's ${file} changes more than the version ${prevVersion} → ${version} (want exactly the ${want} version lines):\n${diff.slice(0, 40).join("\n")}`);
  }
}
// The push below goes to origin. EVERY push URL git would use — all of them, with `insteadOf` /
// `pushInsteadOf` rewrites applied — must be origin's fetch URL (review round 2: `config --get`
// read only the last of several push URLs, and missed pushInsteadOf; both pushed elsewhere).
const fetchUrl = git("remote", "get-url", "origin");
const pushUrls = git("remote", "get-url", "--push", "--all", "origin").split(/\r?\n/).filter(Boolean);
if (!pushUrls.length || pushUrls.some((u) => u !== fetchUrl)) {
  fail(`origin's push URL(s) [${pushUrls.join(", ")}] differ from its fetch URL ${fetchUrl}; refusing`);
}

// ── the tag: absent here and on origin ──
if (run("git", ["rev-parse", "-q", "--verify", `refs/tags/${tag}`]).status === 0) fail(`tag ${tag} exists locally`);
const remoteTag = run("git", ["ls-remote", "--exit-code", "--tags", "origin", `refs/tags/${tag}`]);
if (remoteTag.status === 0) fail(`tag ${tag} exists on origin`);
if (remoteTag.status !== 2) fail(`could not ask origin whether ${tag} exists (git ls-remote exit ${remoteTag.status})`);

// ── crates.io: each crate's version LIST (never the version URL before it exists) ──
// Every page, as bump.ts, crates-io.ts and github-release.ts read it (review B-h1, 2026-11-19).
for (const c of CRATES) {
  const listed: string[] = [];
  try {
    const base = `https://crates.io/api/v1/crates/${c}/versions`;
    const seen = new Set<string>();
    for (let url: string | null = base, page = 1; url; page++) {
      if (seen.has(url) || page > 50) throw new Error("pagination did not end");
      seen.add(url);
      const res = await fetch(url, { headers: { "User-Agent": UA }, signal: AbortSignal.timeout(30_000) });
      if (!res.ok) throw new Error(`HTTP ${res.status} (page ${page})`);
      const j = (await res.json()) as { versions: { num: string }[]; meta?: { next_page?: string | null } };
      listed.push(...j.versions.map((v) => v.num));
      url = j.meta?.next_page ? `${base}${j.meta.next_page}` : null;
    }
  } catch (e) {
    fail(`could not read crates.io's version list for ${c}: ${(e as Error).message}`);
  }
  if (listed.includes(version)) fail(`crates.io already lists ${c} ${version}`);
}
console.log(`guards: clean, main = origin/main + "bump to ${tag}", ${tag} absent here and on origin, crates.io without ${version}`);

// ── the cold gate: CI's own list ──
const g = spawnSync(process.execPath, ["scripts/gate.ts", "--release"], { cwd: repo, stdio: "inherit", timeout: GATE_MS });
if (g.status !== 0) fail(`the gate failed (exit ${g.status}${g.error ? `, ${g.error.message}` : ""})`);
const after = git("status", "--porcelain", "--untracked-files=all");
if (after) fail(`the gate left the tree dirty:\n${after}`);

if (dryRun) {
  console.log(`release (dry-run): every guard and the gate passed for ${tag}; nothing pushed`);
  process.exit(0);
}

// ── ONE push of main, read back; no tag ──
// An explicit refspec and --no-follow-tags: the user's git config (push.followTags, push.default)
// must not add tags or other branches to this push (review round 1).
const push = spawnSync("git", ["push", "--no-follow-tags", "origin", "refs/heads/main:refs/heads/main"], { cwd: repo, stdio: "inherit", timeout: PUSH_MS });
if (push.status !== 0) {
  console.error(`release: git push origin main failed (exit ${push.status}${push.error ? `, ${push.error.message}` : ""}) — check origin/main before retrying`);
  process.exit(1);
}
const remoteMain = git("ls-remote", "origin", "refs/heads/main").split(/\s+/)[0];
if (remoteMain !== head) {
  console.error(`release: after the push, origin/main is ${remoteMain}, not ${head}`);
  process.exit(1);
}
if (run("git", ["ls-remote", "--exit-code", "--tags", "origin", `refs/tags/${tag}`]).status === 0) {
  console.error(`release: a tag ${tag} appeared on origin — nothing here makes one; investigate`);
  process.exit(1);
}
console.log(`pushed main = ${head} (read back), no tag. CI now: checks -> tag ${tag} -> Release page -> crates.io.`);
console.log("Watch: https://github.com/synapticforge1/wasmrt/actions");
