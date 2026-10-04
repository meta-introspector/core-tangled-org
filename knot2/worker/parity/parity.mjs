#!/usr/bin/env node
// compares the worker knot against a native knot2, request by request.
//
//   node parity.mjs setup-native [did]  create the fixture repo on the native knot (or reuse did) and push it
//   node parity.mjs register-worker   point the local worker at the native repo over git
//   node parity.mjs create-worker     create the repo on the worker (artifacts) and push it
//   node parity.mjs compare           run the request matrix against both and diff
//   node parity.mjs set-worker <did>  record a worker repo created and pushed elsewhere
//   node parity.mjs events            diff the ref updates each knot announced on /events
//   node parity.mjs lifecycle         create, push, set default branch and delete on both, diffing
//                                     each response and the events; mints the worker push token
//                                     with CLOUDFLARE_ACCOUNT_ID / CLOUDFLARE_API_TOKEN
//
// NODE_EXTRA_CA_CERTS must name localinfra's root.crt so the pds is trusted.

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "out");
const statePath = join(out, "state.json");
const fixture = join(out, "fixture");

const env = {
  pds: process.env.PARITY_PDS ?? "https://pds.tngl.boltless.dev",
  handle: process.env.PARITY_HANDLE ?? "alice.pds.tngl.boltless.dev",
  password: process.env.PARITY_PASSWORD ?? "password",
  native: process.env.PARITY_NATIVE ?? "http://127.0.0.1:5556",
  nativeDid: process.env.PARITY_NATIVE_DID ?? "did:web:knot2-parity.tngl.boltless.dev",
  worker: process.env.PARITY_WORKER ?? "http://127.0.0.1:8787",
  workerDid: process.env.PARITY_WORKER_DID ?? "did:web:knot-worker.tngl.boltless.dev",
  // what the worker itself can reach the native knot at, for register-worker
  nativeFromWorker: process.env.PARITY_NATIVE_FROM_WORKER ?? "http://127.0.0.1:5556",
  rkey: process.env.PARITY_RKEY ?? "parity",
  git: process.env.GIT ?? "git",
};

const load = () => (existsSync(statePath) ? JSON.parse(readFileSync(statePath, "utf8")) : {});
const save = (state) => writeFileSync(statePath, JSON.stringify(state, null, 2));

async function json(url, init = {}) {
  const response = await fetch(url, init);
  const text = await response.text();
  if (!response.ok) throw new Error(`${init.method ?? "GET"} ${url}: ${response.status} ${text}`);
  return text ? JSON.parse(text) : {};
}

async function session() {
  return json(`${env.pds}/xrpc/com.atproto.server.createSession`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ identifier: env.handle, password: env.password }),
  });
}

async function serviceAuth(access, aud, lxm, seconds = 60) {
  const exp = Math.floor(Date.now() / 1000) + seconds;
  const url = `${env.pds}/xrpc/com.atproto.server.getServiceAuth?aud=${encodeURIComponent(aud)}&lxm=${encodeURIComponent(lxm)}&exp=${exp}`;
  const { token } = await json(url, { headers: { authorization: `Bearer ${access}` } });
  return token;
}

function git(...args) {
  return execFileSync(env.git, args, { cwd: fixture, encoding: "utf8" }).trim();
}

function pushTo(url, bearer) {
  try {
    execFileSync(
      env.git,
      ["-c", `http.extraHeader=Authorization: Bearer ${bearer}`, "push", url, "+refs/heads/*:refs/heads/*", "+refs/tags/*:refs/tags/*"],
      { cwd: fixture, stdio: ["ignore", "inherit", "inherit"] },
    );
  } catch (error) {
    // the command line carries the token; say where the push failed and nothing more
    throw new Error(`git push to ${url} exited ${error.status}`);
  }
}

async function createRepo(base, aud, access) {
  const token = await serviceAuth(access, aud, "sh.tangled.repo.create");
  return json(`${base}/xrpc/sh.tangled.repo.create`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${token}` },
    body: JSON.stringify({ rkey: env.rkey, name: env.rkey, defaultBranch: "main" }),
  });
}

async function pushNative(repoDid, accessJwt) {
  const push = await serviceAuth(accessJwt, env.nativeDid, "sh.tangled.repo.push", 300);
  pushTo(`${env.native}/${repoDid}`, push);
}

async function setupNative() {
  const { accessJwt, did } = await session();
  const repoDid = process.argv[3] ?? (await createRepo(env.native, env.nativeDid, accessJwt)).repoDid;
  save({ ...load(), owner: did, native: repoDid });
  await pushNative(repoDid, accessJwt);
  console.log(`native repo ${repoDid}`);
}

async function registerWorker() {
  const state = load();
  if (!state.native) throw new Error("run setup-native first");
  await json(`${env.worker}/_dev/register`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      did: state.native,
      owner: state.owner,
      rkey: env.rkey,
      name: env.rkey,
      artifacts: "parity-dev",
      remote: `${env.nativeFromWorker}/${state.native}`,
      created_at: Math.floor(Date.now() / 1000),
      default_branch: null,
    }),
  });
  save({ ...state, worker: state.native });
  console.log(`worker reads ${state.native} from the native knot`);
}

async function setWorker() {
  const did = process.argv[3];
  if (!did) throw new Error("usage: parity.mjs set-worker <did>");
  const { did: owner } = await session();
  save({ ...load(), owner, worker: did });
  console.log(`worker repo ${did}`);
}

function replay(base, wait = 5000) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`${base.replace(/^http/, "ws")}/events?cursor=0`);
    const frames = [];
    socket.addEventListener("message", (event) => frames.push(JSON.parse(event.data)));
    socket.addEventListener("error", (event) => reject(new Error(`${base}/events: ${event.message ?? "socket error"}`)));
    setTimeout(() => {
      socket.close();
      resolve(frames);
    }, wait);
  });
}

function shapeEvent(frame, did) {
  const event = structuredClone(frame.event);
  event.repo = event.repo === did ? "<repo>" : event.repo;
  const inputs = event.meta?.langBreakdown?.inputs;
  if (inputs) inputs.sort((a, b) => a.lang.localeCompare(b.lang));
  return {
    nsid: frame.nsid,
    event,
    rkeyIsTid: /^[2-7a-z]{13}$/.test(frame.rkey),
    createdIsNanos: Number.isInteger(frame.created) && frame.created > 1e18,
  };
}

function diffEvents(native, worker) {
  console.log(`native ${native.length} events, worker ${worker.length} events`);
  let same = 0;
  const count = Math.max(native.length, worker.length);
  for (let i = 0; i < count; i++) {
    const found = firstDifference(native[i] ?? null, worker[i] ?? null, `$[${i}]`);
    if (found) console.log(`✗ ${found}`);
    else same++;
  }
  console.log(`${same}/${count} events identical`);
  return same === count;
}

async function events() {
  const state = load();
  // each knot's stream also carries other repos; keep the parity repo's own updates
  const mine = (frames, did) => frames.filter((frame) => frame.event?.repo === did);
  const native = mine(await replay(env.native), state.native).map((frame) => shapeEvent(frame, state.native));
  const worker = mine(await replay(env.worker), state.worker).map((frame) => shapeEvent(frame, state.worker));
  const same = diffEvents(native, worker);
  writeFileSync(join(out, "events.json"), JSON.stringify({ native, worker }, null, 2));
  process.exitCode = same ? 0 : 1;
}

async function createWorker() {
  const { accessJwt, did } = await session();
  const created = await createRepo(env.worker, env.workerDid, accessJwt);
  const token = process.env.PARITY_ARTIFACTS_TOKEN;
  if (!token) throw new Error("set PARITY_ARTIFACTS_TOKEN to a write token for the new artifacts repo");
  pushTo(`${env.worker}/${created.repoDid}`, token);
  save({ ...load(), owner: did, worker: created.repoDid });
  console.log(`worker repo ${created.repoDid}`);
}

function matrix(state) {
  const sha = (rev) => git("rev-parse", rev);
  const n = encodeURIComponent;
  const shas = {
    head: sha("main"),
    signed: sha("main"),
    rename: sha("main~1"),
    merge: sha("main~2"),
    root: sha("v0.1^{commit}"),
    second: sha("stale"),
    feature: sha("feature"),
  };
  // each request is run against both knots with that knot's repo did
  const reads = [
    ["tree", "ref=main"],
    ["tree", ""],
    ["tree", "ref=main&path=src"],
    ["tree", "ref=main&path=unicode"],
    ["tree", "ref=v0.1"],
    ["tree", "ref=feature&path=go"],
    ["tree", `ref=${shas.merge}`],
    ["tree", "ref=main&path=missing"],
    ["tree", "ref=main&path=README.md"],
    ["tree", "ref=main&path=vendor/dep"],
    ["tree", "ref=nope"],
    ["tree", "ref=refs/cobs/x"],
    ["tree", "ref=main~2"],
    ["log", "ref=main"],
    ["log", "ref=main&limit=2"],
    ["log", "ref=main&limit=2&cursor=2"],
    ["log", "ref=feature"],
    ["log", "ref=v0.2"],
    ["log", "ref=main&limit=0"],
    ["log", "ref=main&limit=abc"],
    ["branches", ""],
    ["branches", "limit=1"],
    ["branches", "limit=1&cursor=1"],
    ["branch", "name=main"],
    ["branch", "name=feature"],
    ["branch", "name=nope"],
    ["branch", ""],
    ["tags", ""],
    ["tags", "limit=1&cursor=1"],
    ["tag", "tag=v0.1"],
    ["tag", "tag=v0.2"],
    ["tag", "tag=refs/tags/v0.3"],
    ["tag", "tag=nope"],
    ["tag", ""],
    ["blob", "ref=main&path=README.md"],
    ["blob", "ref=main&path=src/lib.rs"],
    ["blob", "ref=main&path=assets/pixel.png"],
    ["blob", "ref=main&path=assets/blob.bin"],
    ["blob", "ref=main&path=link"],
    ["blob", "ref=main&path=script.sh"],
    ["blob", "ref=main&path=nonl.txt"],
    ["blob", `ref=main&path=${n("unicode/naïve file.txt")}`],
    ["blob", "ref=main&path=big.txt"],
    ["blob", "ref=main&path=vendor/dep"],
    ["blob", "ref=main&path=src"],
    ["blob", "ref=main&path=missing.txt"],
    ["blob", "ref=main"],
    ["blob", "ref=main&path=README.md&raw=true"],
    ["blob", "ref=main&path=assets/pixel.png&raw=true"],
    ["blob", "ref=main&path=assets/blob.bin&raw=true"],
    ["blob", "ref=v0.1&path=docs/guide.md"],
    ["diff", "ref=main"],
    ["diff", `ref=${shas.rename}`],
    ["diff", `ref=${shas.merge}`],
    ["diff", `ref=${shas.root}`],
    ["diff", "ref=v0.2"],
    ["diff", `ref=${shas.second}`],
    ["compare", "rev1=v0.1&rev2=main"],
    ["compare", "rev1=main&rev2=feature"],
    ["compare", "rev1=feature&rev2=main"],
    ["compare", `rev1=${shas.root}&rev2=${shas.second}`],
    ["compare", "rev1=v0.2&rev2=v0.3"],
    ["compare", "rev1=main"],
    ["compare", "rev1=nope&rev2=main"],
    ["languages", "ref=main"],
    ["languages", "ref=v0.1"],
    ["languages", ""],
    ["getDefaultBranch", ""],
  ].map(([method, query]) => ({ nsid: `sh.tangled.repo.${method}`, query, repo: true }));
  const others = [
    { nsid: "sh.tangled.git.listRefs", query: "", repo: true },
    { nsid: "sh.tangled.git.listRefs", query: "limit=2", repo: true },
    { nsid: "sh.tangled.git.listRefs", query: "limit=2&cursor=2", repo: true },
    { nsid: "sh.tangled.repo.describeRepo", query: "", repoDid: true },
    { nsid: "sh.tangled.repo.tree", query: "ref=main", repo: "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa" },
    { nsid: "sh.tangled.repo.tree", query: "ref=main", repo: "not-a-did" },
    { nsid: "sh.tangled.repo.log", query: "ref=main", ownerRkey: true },
  ];
  return [...reads, ...others];
}

function url(base, did, owner, request) {
  const params = new URLSearchParams(request.query);
  if (request.repo === true) params.set("repo", did);
  else if (typeof request.repo === "string") params.set("repo", request.repo);
  if (request.repoDid) params.set("repoDid", did);
  if (request.ownerRkey) params.set("repo", `${owner}/${env.rkey}`);
  const query = params.toString();
  return `${base}/xrpc/${request.nsid}${query ? `?${query}` : ""}`;
}

const HEADERS = [
  "content-type",
  "etag",
  "cache-control",
  "content-security-policy",
  "x-content-type-options",
  "content-disposition",
  "link",
];

async function capture(target) {
  const response = await fetch(target);
  const body = Buffer.from(await response.arrayBuffer());
  const headers = Object.fromEntries(HEADERS.map((name) => [name, response.headers.get(name)]));
  return { status: response.status, headers, body };
}

function firstDifference(a, b, path = "$") {
  if (typeof a !== typeof b) return `${path}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length)
      return `${path}: array length ${a.length} vs ${Array.isArray(b) ? b.length : "non-array"}`;
    for (let i = 0; i < a.length; i++) {
      const found = firstDifference(a[i], b[i], `${path}[${i}]`);
      if (found) return found;
    }
    return null;
  }
  if (a && typeof a === "object") {
    const keys = [...new Set([...Object.keys(a), ...Object.keys(b ?? {})])];
    for (const key of keys) {
      if (!(key in a) || !(key in (b ?? {}))) return `${path}.${key}: present on one side only`;
      const found = firstDifference(a[key], b[key], `${path}.${key}`);
      if (found) return found;
    }
    return null;
  }
  return a === b ? null : `${path}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`;
}

async function compare() {
  const state = load();
  if (!state.native || !state.worker) throw new Error("set up both repos first");
  const requests = matrix(state);
  const normalize = (buffer) =>
    buffer
      .toString("latin1")
      .split(state.worker)
      .join(state.native)
      .split(env.workerDid)
      .join(env.nativeDid)
      .split(env.worker)
      .join(env.native);
  let same = 0;
  const differing = [];
  for (const request of requests) {
    const nativeUrl = url(env.native, state.native, state.owner, request);
    const workerUrl = url(env.worker, state.worker, state.owner, request);
    const [native, worker] = await Promise.all([capture(nativeUrl), capture(workerUrl)]);
    const label = `${request.nsid}?${request.query}`;
    const problems = [];
    if (native.status !== worker.status) problems.push(`status ${native.status} vs ${worker.status}`);
    for (const name of HEADERS) {
      const a = native.headers[name];
      const b = worker.headers[name] && normalize(Buffer.from(worker.headers[name], "latin1"));
      if (a !== b) problems.push(`header ${name}: ${JSON.stringify(a)} vs ${JSON.stringify(b)}`);
    }
    const a = native.body.toString("latin1");
    const b = normalize(worker.body);
    if (a !== b) {
      let detail = `body differs (${native.body.length} vs ${worker.body.length} bytes)`;
      try {
        detail = `body ${firstDifference(JSON.parse(a), JSON.parse(b))}`;
      } catch {}
      problems.push(detail);
    }
    if (problems.length === 0) same++;
    else differing.push({ label, problems, native: a.slice(0, 400), worker: b.slice(0, 400) });
  }
  for (const diff of differing) {
    console.log(`\n✗ ${diff.label}`);
    diff.problems.forEach((problem) => console.log(`    ${problem}`));
  }
  console.log(`\n${same}/${requests.length} identical`);
  writeFileSync(join(out, "compare.json"), JSON.stringify(differing, null, 2));
  process.exitCode = differing.length ? 1 : 0;
}

// a write token for the worker repo's artifacts remote, minted the way an
// operator would hand one out: through the cloudflare api, not the knot
async function artifactsWriteToken(repoDid) {
  const { CLOUDFLARE_ACCOUNT_ID: account, CLOUDFLARE_API_TOKEN: api } = process.env;
  if (!account || !api) throw new Error("set CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN to mint a push token");
  const namespace = process.env.PARITY_ARTIFACTS_NAMESPACE ?? "knot-parity";
  const repo = repoDid.replace(/^did:/, "").replace(/[^A-Za-z0-9._-]/g, "-");
  const { result } = await json(
    `https://api.cloudflare.com/client/v4/accounts/${account}/artifacts/namespaces/${namespace}/tokens`,
    {
      method: "POST",
      headers: { authorization: `Bearer ${api}`, "content-type": "application/json" },
      body: JSON.stringify({ repo, scope: "write", ttl: 900 }),
    },
  );
  return result.plaintext;
}

async function call(base, aud, accessJwt, nsid, body) {
  const token = await serviceAuth(accessJwt, aud, nsid);
  const response = await fetch(`${base}/xrpc/${nsid}`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${token}` },
    body: JSON.stringify(body),
  });
  return { status: response.status, body: await response.text() };
}

// create, push, move the default branch, delete: the same steps on both knots,
// each response compared with the repo did masked, then the events each emitted
async function lifecycle() {
  const { accessJwt } = await session();
  const rkey = process.env.PARITY_RKEY ?? `life-${Date.now().toString(36)}`;
  const knots = {
    native: { base: env.native, aud: env.nativeDid, push: async (did) => pushNative(did, accessJwt) },
    worker: { base: env.worker, aud: env.workerDid, push: async (did) => pushTo(`${env.worker}/${did}`, await artifactsWriteToken(did)) },
  };
  const steps = {};
  const step = (side, label, did, reply) => {
    let body = reply.body.split(did).join("<repo>");
    try {
      body = JSON.parse(body);
      // each knot signs with its own key
      if (typeof body.key === "string" && /^z[1-9A-HJ-NP-Za-km-z]+$/.test(body.key)) body.key = "<multibase key>";
    } catch {}
    (steps[label] ??= {})[side] = { status: reply.status, body };
  };
  const dids = {};
  for (const [side, knot] of Object.entries(knots)) {
    const post = (nsid, body) => call(knot.base, knot.aud, accessJwt, nsid, body);
    const read = async (nsid, query) => {
      const response = await fetch(`${knot.base}/xrpc/${nsid}?repo=${dids[side]}${query ? `&${query}` : ""}`);
      return { status: response.status, body: await response.text() };
    };
    const created = await post("sh.tangled.repo.create", { rkey, name: rkey, defaultBranch: "main" });
    if (created.status !== 200) throw new Error(`${side} create: ${created.status} ${created.body}`);
    const did = (dids[side] = JSON.parse(created.body).repoDid);
    step(side, "create", did, created);
    step(side, "create again", did, await post("sh.tangled.repo.create", { rkey, name: rkey, defaultBranch: "main" }));
    step(side, "getDefaultBranch empty", did, await read("sh.tangled.repo.getDefaultBranch"));
    step(side, "branches empty", did, await read("sh.tangled.repo.branches"));
    await knot.push(did);
    step(side, "getDefaultBranch pushed", did, await read("sh.tangled.repo.getDefaultBranch"));
    step(side, "setDefaultBranch feature", did, await post("sh.tangled.repo.setDefaultBranch", { repo: did, defaultBranch: "feature" }));
    step(side, "getDefaultBranch feature", did, await read("sh.tangled.repo.getDefaultBranch"));
    step(side, "tree default", did, await read("sh.tangled.repo.tree"));
    step(side, "setDefaultBranch missing", did, await post("sh.tangled.repo.setDefaultBranch", { repo: did, defaultBranch: "nope" }));
    step(side, "setDefaultBranch main", did, await post("sh.tangled.repo.setDefaultBranch", { repo: did, defaultBranch: "main" }));
    step(side, "delete", did, await post("sh.tangled.repo.delete", { repo: did }));
    step(side, "tree deleted", did, await read("sh.tangled.repo.tree", "ref=main"));
    step(side, "delete again", did, await post("sh.tangled.repo.delete", { repo: did }));
    console.log(`${side} ${did}`);
  }
  let same = 0;
  for (const [label, { native, worker }] of Object.entries(steps)) {
    const found = firstDifference(native, worker, label);
    if (found) console.log(`✗ ${found}`);
    else same++;
  }
  console.log(`${same}/${Object.keys(steps).length} lifecycle steps identical`);
  // the worker emits push events after answering; give it a moment
  await new Promise((resolve) => setTimeout(resolve, 3000));
  const native = (await replay(env.native)).filter((f) => f.event?.repo === dids.native).map((f) => shapeEvent(f, dids.native));
  const worker = (await replay(env.worker)).filter((f) => f.event?.repo === dids.worker).map((f) => shapeEvent(f, dids.worker));
  const sameEvents = diffEvents(native, worker);
  writeFileSync(join(out, "lifecycle.json"), JSON.stringify({ dids, steps, events: { native, worker } }, null, 2));
  process.exitCode = same === Object.keys(steps).length && sameEvents ? 0 : 1;
}

const commands = {
  "setup-native": setupNative,
  lifecycle,
  "register-worker": registerWorker,
  "create-worker": createWorker,
  "set-worker": setWorker,
  compare,
  events,
};
const command = commands[process.argv[2]];
if (!command) {
  console.error(`usage: parity.mjs ${Object.keys(commands).join("|")}`);
  process.exit(2);
}
await command();
