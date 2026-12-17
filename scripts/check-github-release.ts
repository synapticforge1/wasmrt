// SPDX-License-Identifier: MIT OR Apache-2.0
// Self-test of scripts/github-release.ts against a mock GitHub REST API (`node:http`): each case
// sets the mock's state, runs the script as a subprocess with GITHUB_API_URL pointing at the mock,
// and asserts the exit code, how many writes (POSTs) were sent, and a fragment of the output. A check
// never seen to fail is not a check: this one was inverted by mutants (cmem/releasing.md § Tooling).
//
//   bun scripts/check-github-release.ts [path/to/github-release.ts]
//
// Runs in the release workflow's `checks` job, before any job that holds a write token.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";

const SCRIPT = process.argv[2] ?? join(import.meta.dirname!, "github-release.ts");
const REPO = "acme/widget";
const SHA = "a".repeat(40);
const OTHER = "b".repeat(40);
const TAGOBJ = "c".repeat(40);
const NEWOBJ = "d".repeat(40);

const dir = mkdtempSync(join(tmpdir(), "wasmrt-release-"));
const CHANGELOG = join(dir, "CHANGELOG.md");
const OUTPUT = join(dir, "github-output");
writeFileSync(CHANGELOG, [
  "# Changelog", "", "## [Unreleased]", "", "## [1.2.3] — 2026-11-09 — a test release", "",
  "### Fixed", "- the widget", "", "## [1.2.2] — empty next", "", "## [1.2.1] — older", "- x", "",
].join("\n"));

type Tag = { kind: "lightweight" | "annotated"; commit: string } | null;
interface State {
  tag: Tag;
  tagAfterPost?: Tag; // the tag as reads after the first write see it
  release: boolean; // a release already exists for the tag
  postStatus: number; // what POST /releases answers
  tagObjStatus: number; // what POST git/tags answers
  refStatus: number; // what POST git/refs answers
  draftBack: boolean; // the read-back says draft: true
  stall: boolean; // never answer the ref request in time
  otherTags: string[]; // tags on GitHub besides v1.2.3 (matching-refs)
  listed: string[]; // crates crates.io lists at 1.2.3
  draft: boolean; // a hidden DRAFT release for v1.2.3 exists
  cratesPaging: "" | "repeat" | "404on2"; // the version list's paging misbehaves
  draftOnPage2: boolean; // 100 other releases, then the draft on page 2
}
let state: State;
let posts: { path: string; body: any }[] = [];
let requests = 0;

function send(res: ServerResponse, status: number, json: unknown) {
  res.writeHead(status, { "Content-Type": "application/json" });
  res.end(JSON.stringify(json));
}
function readBody(req: IncomingMessage): Promise<string> {
  return new Promise((ok) => {
    let s = "";
    req.on("data", (c) => (s += c));
    req.on("end", () => ok(s));
  });
}

const server = createServer(async (req, res) => {
  requests++;
  const path = new URL(req.url ?? "/", "http://x").pathname;
  const t = "v1.2.3";
  if (req.method === "POST") {
    const body = JSON.parse(await readBody(req));
    posts.push({ path, body });
    if (path === `/repos/${REPO}/git/tags`) return send(res, state.tagObjStatus, { sha: NEWOBJ });
    if (path === `/repos/${REPO}/git/refs`) {
      // A created ref points at the tag object just made, which peels to the POSTed commit.
      if (state.refStatus === 201 && state.tagAfterPost === undefined) state.tagAfterPost = { kind: "annotated", commit: SHA };
      return send(res, state.refStatus, { ref: body.ref });
    }
    if (path === `/repos/${REPO}/releases`) return send(res, state.postStatus, { id: 1 });
    return send(res, 500, { message: `mock: no route POST ${path}` });
  }
  const tag = posts.length && state.tagAfterPost !== undefined ? state.tagAfterPost : state.tag;
  if (path === `/repos/${REPO}/git/matching-refs/tags/v`) {
    const refs = [...state.otherTags, ...(tag ? [t] : [])].map((n) => ({ ref: `refs/tags/${n}` }));
    return send(res, 200, refs);
  }
  let m: RegExpMatchArray | null;
  if ((m = path.match(/^\/api\/v1\/crates\/([\w-]+)\/versions$/))) {
    const pg = new URL(req.url ?? "/", "http://x").searchParams.get("page");
    if (state.cratesPaging === "repeat") return send(res, 200, { versions: [{ num: "0.1.0" }], meta: { next_page: "?page=2" } });
    if (state.cratesPaging === "404on2") {
      return pg === "2" ? send(res, 404, {}) : send(res, 200, { versions: [{ num: "0.1.0" }], meta: { next_page: "?page=2" } });
    }
    return send(res, 200, { versions: state.listed.includes(m[1]) ? [{ num: "1.2.3" }, { num: "1.2.2" }] : [{ num: "1.2.2" }], meta: { next_page: null } });
  }
  if (path === `/repos/${REPO}/releases` && req.method === "GET") {
    const pg = new URL(req.url ?? "/", "http://x").searchParams.get("page") ?? "1";
    if (state.draftOnPage2) {
      return pg === "1"
        ? send(res, 200, Array.from({ length: 100 }, (_, i) => ({ tag_name: `v0.0.${i}`, draft: false })))
        : send(res, 200, [{ tag_name: t, draft: true, id: 9 }]);
    }
    return send(res, 200, state.draft ? [{ tag_name: t, draft: true, id: 9 }] : [{ tag_name: "v1.2.2", draft: false }]);
  }
  if (path === `/repos/${REPO}/git/ref/tags/${t}`) {
    if (state.stall) await new Promise((r) => setTimeout(r, 5000));
    if (!tag) return send(res, 404, { message: "Not Found" });
    const object = tag.kind === "annotated" ? { type: "tag", sha: TAGOBJ } : { type: "commit", sha: tag.commit };
    return send(res, 200, { ref: `refs/tags/${t}`, object });
  }
  if (path === `/repos/${REPO}/git/tags/${TAGOBJ}` && tag) {
    return send(res, 200, { object: { type: "commit", sha: tag.commit } });
  }
  if (path === `/repos/${REPO}/releases/tags/${t}`) {
    const made = posts.some((p) => p.path.endsWith("/releases")) && state.postStatus === 201;
    return state.release || made
      ? send(res, 200, {
        tag_name: t, draft: state.draftBack, html_url: "https://example/r", author: { login: "github-actions[bot]" },
      })
      : send(res, 404, { message: "Not Found" });
  }
  return send(res, 500, { message: `mock: no route ${req.method} ${path}` });
});
await new Promise<void>((ok) => server.listen(0, "127.0.0.1", ok));
const port = (server.address() as { port: number }).port;

let pass = 0, failed = 0;
function check(name: string, ok: boolean, detail: string) {
  if (ok) pass++;
  else {
    failed++;
    console.log(`  FAIL: ${name} — ${detail}`);
  }
}

const base: State = {
  tag: { kind: "lightweight", commit: SHA }, release: false, postStatus: 201, tagObjStatus: 201, refStatus: 201,
  draftBack: false, stall: false, otherTags: ["v1.2.2", "v1.1.0"], listed: [], draft: false,
  cratesPaging: "", draftOnPage2: false,
};
const ALL_CRATES = ["wasmrt-core", "wasmrt-capi", "wasmrt"];

function runScript(env: Record<string, string>, args: string[]): Promise<{ code: number; out: string }> {
  return new Promise((ok) => {
    const p = spawn(process.execPath, [SCRIPT, ...args], { env, stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    // A script that never ends is a failure, not a hang of the self-test (review round 2).
    const kill = setTimeout(() => { out += "\n[self-test: killed after 15 s]"; p.kill(); }, 15_000);
    p.stdout.on("data", (c) => (out += c));
    p.stderr.on("data", (c) => (out += c));
    p.on("close", (code) => { clearTimeout(kill); ok({ code: code ?? -1, out }); });
  });
}

async function run(
  name: string,
  s: Partial<State>,
  want: { code: number; posts: number; out: string; requests?: number },
  env: Record<string, string> = {},
  args: string[] = ["page"],
) {
  state = { ...base, ...s };
  posts = [];
  requests = 0;
  writeFileSync(OUTPUT, "");
  const { code, out } = await runScript({
    PATH: process.env.PATH ?? "",
    SystemRoot: process.env.SystemRoot ?? "",
    GITHUB_REPOSITORY: REPO, VERSION: "1.2.3", GITHUB_SHA: SHA, GITHUB_TOKEN: "t0ken", GITHUB_OUTPUT: OUTPUT,
    GITHUB_API_URL: `http://127.0.0.1:${port}`, WASMRT_HTTP_TIMEOUT_MS: "1500", WASMRT_CHANGELOG: CHANGELOG,
    CRATES: ALL_CRATES.join(","), CRATES_API_URL: `http://127.0.0.1:${port}`,
    ...env,
  }, args);
  const reqOk = want.requests === undefined || requests === want.requests;
  check(
    name,
    code === want.code && posts.length === want.posts && out.includes(want.out) && reqOk,
    `exit ${code} (want ${want.code}), ${posts.length} POST (want ${want.posts}), ${requests} requests, output: ${
      out.trim().slice(0, 240)
    }`,
  );
  return posts;
}
const output = () => readFileSync(OUTPUT, "utf8");

// ── state: is this push of main a release? ──
await run("state, tag absent: new", { tag: null }, { code: 0, posts: 0, out: "state=new" }, {}, ["state"]);
check("state=new reaches GITHUB_OUTPUT", output() === "state=new\n", JSON.stringify(output()));
await run("state, tag on this commit: rerun", {}, { code: 0, posts: 0, out: "state=rerun" }, {}, ["state"]);
check("state=rerun reaches GITHUB_OUTPUT", output() === "state=rerun\n", JSON.stringify(output()));
await run("state, annotated tag here (peeled): rerun", { tag: { kind: "annotated", commit: SHA } }, {
  code: 0, posts: 0, out: "state=rerun",
}, {}, ["state"]);
await run("state, tag elsewhere, release finished: none", { tag: { kind: "lightweight", commit: OTHER }, release: true, listed: ALL_CRATES }, {
  code: 0, posts: 0, out: "state=none",
}, {}, ["state"]);
check("state=none reaches GITHUB_OUTPUT", output() === "state=none\n", JSON.stringify(output()));
// Review round 1: the tag alone is not the release.
await run("state, tag elsewhere, a crate never published: UNFINISHED, red", {
  tag: { kind: "lightweight", commit: OTHER }, release: true, listed: ["wasmrt-core", "wasmrt-capi"],
}, { code: 1, posts: 0, out: "crates.io missing: wasmrt" }, {}, ["state"]);
check("an unfinished release writes no state", output() === "", JSON.stringify(output()));
await run("state, tag elsewhere, no page: UNFINISHED, red", { tag: { kind: "lightweight", commit: OTHER }, listed: ALL_CRATES }, {
  code: 1, posts: 0, out: "page: missing",
}, {}, ["state"]);
await run("state, tag absent but a higher tag exists: not new, red", { tag: null, otherTags: ["v1.2.4", "v1.2.2"] }, {
  code: 1, posts: 0, out: "v1.2.4 exists",
}, {}, ["state"]);
await run("state, tag absent but crates.io lists the version: the tag was lost, red", { tag: null, listed: ["wasmrt-core"] }, {
  code: 1, posts: 0, out: "the tag was lost",
}, {}, ["state"]);
// Review round 2.
const many = Array.from({ length: 150 }, (_, i) => `v0.${i}.0`);
await run("state with 150 tags (matching-refs ignores paging): new, in few requests", { tag: null, otherTags: many }, {
  code: 0, posts: 0, out: "state=new",
}, {}, ["state"]);
check("150 tags cost ONE tag listing, not a loop", requests < 10, `${requests} requests`);
await run("state, crates.io paging that repeats forever: red, and it ends", { tag: null, cratesPaging: "repeat" }, {
  code: 1, posts: 0, out: "pagination did not end",
}, {}, ["state"]);
await run("state, crates.io page 2 answers 404: an error, not 'no such crate'", { tag: null, cratesPaging: "404on2" }, {
  code: 1, posts: 0, out: "HTTP 404 (page 2)",
}, {}, ["state"]);
await run("state, a trailing comma in CRATES is harmless", { tag: null }, { code: 0, posts: 0, out: "state=new" }, {
  CRATES: `${ALL_CRATES.join(",")},`,
}, ["state"]);
await run("state, a tag elsewhere still in flight: the message says to wait", {
  tag: { kind: "lightweight", commit: OTHER }, listed: [],
}, { code: 1, posts: 0, out: "STILL IN PROGRESS" }, {}, ["state"]);

// ── tag: CI's annotated tag on this commit ──
const tagged = await run("tag absent: created, read back", { tag: null }, { code: 0, posts: 2, out: "created (annotated" }, {}, ["tag"]);
check(
  "tag POSTs: an annotated object on the commit, then the ref to that object",
  tagged[0]?.path === `/repos/${REPO}/git/tags` && tagged[0].body.tag === "v1.2.3" && tagged[0].body.object === SHA &&
    tagged[0].body.type === "commit" && tagged[1]?.path === `/repos/${REPO}/git/refs` &&
    tagged[1].body.ref === "refs/tags/v1.2.3" && tagged[1].body.sha === NEWOBJ,
  JSON.stringify(tagged),
);
await run("tag already on this commit: nothing written", {}, { code: 0, posts: 0, out: "already on" }, {}, ["tag"]);
await run("tag elsewhere: refused, nothing written, says a re-run cannot help", { tag: { kind: "annotated", commit: OTHER } }, {
  code: 1, posts: 0, out: "re-running this run cannot succeed",
}, {}, ["tag"]);
await run("tag absent but a higher tag exists: refused, nothing written", { tag: null, otherTags: ["v1.3.0"] }, {
  code: 1, posts: 0, out: "v1.3.0 exists",
}, {}, ["tag"]);
await run("tag object refused (422): exit 1, no ref", { tag: null, tagObjStatus: 422 }, {
  code: 1, posts: 1, out: "POST tag object",
}, {}, ["tag"]);
await run("ref refused (422): exit 1", { tag: null, refStatus: 422 }, { code: 1, posts: 2, out: "POST ref" }, {}, ["tag"]);
await run("tag read back elsewhere: exit 1", { tag: null, tagAfterPost: { kind: "lightweight", commit: OTHER } }, {
  code: 1, posts: 2, out: "after creating it",
}, {}, ["tag"]);
await run("tag --dry-run: nothing written", { tag: null }, { code: 0, posts: 0, out: "dry-run: would create" }, {}, [
  "tag", "--dry-run",
]);
await run("tag, no token: refused before any write", { tag: null }, { code: 1, posts: 0, out: "GITHUB_TOKEN is not set" }, {
  GITHUB_TOKEN: "",
}, ["tag"]);

// ── page: 0. the CHANGELOG must describe the version — refused before any request ──
await run("no CHANGELOG section: refused, no request", {}, { code: 1, posts: 0, out: "no CHANGELOG section", requests: 0 }, {
  VERSION: "9.9.9",
});
await run("empty CHANGELOG section: refused, no request", {}, { code: 1, posts: 0, out: "is empty", requests: 0 }, {
  VERSION: "1.2.2",
});
// The section rule is release-record.ts's (review round 1, 2026-11-12): exact heading, fences and
// comments are not body, a heading in a fence is not a heading.
const CL2 = join(dir, "CHANGELOG2.md");
writeFileSync(CL2, "## [1.2.4]-rc.1\n- x\n\n## [1.2.5]\n<!-- later -->\n\n## [1.2.3]\n```\n## [1.2.6]\n- y\n```\n- z\n");
await run("`## [1.2.4]-rc.1` is not 1.2.4's section: no request", {}, { code: 1, posts: 0, out: "no CHANGELOG section", requests: 0 }, {
  VERSION: "1.2.4", WASMRT_CHANGELOG: CL2,
});
await run("a body that is only a comment is empty: no request", {}, { code: 1, posts: 0, out: "is empty", requests: 0 }, {
  VERSION: "1.2.5", WASMRT_CHANGELOG: CL2,
});
await run("a heading inside a code fence is not a heading: no request", {}, { code: 1, posts: 0, out: "no CHANGELOG section", requests: 0 }, {
  VERSION: "1.2.6", WASMRT_CHANGELOG: CL2,
});
// 1. The tag must exist and peel to this run's commit — never a POST otherwise.
await run("missing tag: refused, no POST", { tag: null }, { code: 1, posts: 0, out: "does not exist on GitHub" });
await run("tag at another commit: refused, no POST", { tag: { kind: "lightweight", commit: OTHER } }, {
  code: 1, posts: 0, out: "refusing",
});
await run("annotated tag at another commit: refused", { tag: { kind: "annotated", commit: OTHER } }, {
  code: 1, posts: 0, out: "refusing",
});
// 2. An existing release: done, no write.
await run("release already there: exit 0, no POST", { release: true }, { code: 0, posts: 0, out: "already exists" });
await run("a hidden DRAFT for the tag: refused, no POST", { draft: true }, { code: 1, posts: 0, out: "a DRAFT release" });
await run("a hidden DRAFT on the second page of releases: refused, no POST", { draftOnPage2: true }, {
  code: 1, posts: 0, out: "a DRAFT release",
});
const CL3 = join(dir, "CHANGELOG3.md");
writeFileSync(CL3, "## [1.2.3] — a title <!-- note to self -->\n\n- the change\n");
const titled = await run("an inline comment in the heading stays out of the page title", {}, { code: 0, posts: 1, out: "created" }, {
  WASMRT_CHANGELOG: CL3,
});
check("the title has no comment", titled[0]?.body?.name === "[1.2.3] — a title", JSON.stringify(titled[0]?.body?.name));
// Review round 3: inline code is TEXT — the title keeps it (the CHANGELOG's [0.9.0] heading has this shape).
writeFileSync(CL3, "## [1.2.3] — the `wasmrt.h` C ABI <!-- x -->\n\n- the change\n");
const coded = await run("an inline-code span in the heading stays in the title", {}, { code: 0, posts: 1, out: "created" }, { WASMRT_CHANGELOG: CL3 });
check("the title keeps its inline code", coded[0]?.body?.name === "[1.2.3] — the `wasmrt.h` C ABI", JSON.stringify(coded[0]?.body?.name));
// 3. Create, read back, re-check.
const made = await run("lightweight tag: created", {}, { code: 0, posts: 1, out: "created by github-actions[bot]" });
const b = made[0]?.body;
check(
  "POST body: tag, CHANGELOG title and section, not a draft, no target_commitish",
  !!b && b.tag_name === "v1.2.3" && b.name === "[1.2.3] — 2026-11-09 — a test release" &&
    b.body === "### Fixed\n- the widget" && b.draft === false && b.prerelease === false &&
    !("generate_release_notes" in b) && !("target_commitish" in b),
  JSON.stringify(b),
);
await run("annotated tag (peeled): created", { tag: { kind: "annotated", commit: SHA } }, {
  code: 0, posts: 1, out: "created",
});
await run("POST answers 422: exit 1", { postStatus: 422 }, { code: 1, posts: 1, out: "HTTP 422" });
await run("read-back is a draft: exit 1", { draftBack: true }, { code: 1, posts: 1, out: "read-back" });
await run("tag moved after the POST: exit 1", { tagAfterPost: { kind: "lightweight", commit: OTHER } }, {
  code: 1, posts: 1, out: "after the POST",
});
// Dry run, missing token, bad input, time limit.
await run("page --dry-run: every check, no POST", {}, { code: 0, posts: 0, out: "dry-run: would POST" }, {}, [
  "page", "--dry-run",
]);
await run("page, no token: refused before any POST", {}, { code: 1, posts: 0, out: "GITHUB_TOKEN is not set" }, {
  GITHUB_TOKEN: "",
});
await run("VERSION not X.Y.Z: refused", {}, { code: 1, posts: 0, out: "is not X.Y.Z", requests: 0 }, { VERSION: "v1.2.3" });
await run("no command: refused", {}, { code: 1, posts: 0, out: "state | tag | page", requests: 0 }, {}, []);
await run("unknown argument: refused", {}, { code: 1, posts: 0, out: "unknown argument" }, {}, ["page", "--force"]);
await run("a stalled API: the time limit fails it", { stall: true }, { code: 1, posts: 0, out: "no answer within 1500 ms" });

server.closeAllConnections();
server.close();
rmSync(dir, { recursive: true, force: true });
console.log(`\ngithub-release self-test: ${pass} passed, ${failed} failed`);
process.exit(failed === 0 ? 0 : 1);
