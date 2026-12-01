import { afterEach, describe, expect, it, vi } from "vitest";
import worker, { PreviewStore, type Env } from "../src/index";

const alice = "did:plc:alice";
const bob = "did:plc:bob";
const READ = "read-s3cret";
const ADMIN = "admin-s3cret";

const environment = (tokens: Partial<Env> = { FEATURE_PREVIEWS_TOKEN: READ, FEATURE_PREVIEWS_ADMIN_TOKEN: ADMIN }) => {
  const storage = new Map<string, unknown>();
  const stats = { loads: 0 };
  const env = {
    ...tokens,
    RESOLVE_HANDLE_URL: "https://resolver.test/resolve",
    // every get is a fresh object over the same storage, like a durable object that was evicted
    PREVIEWS: {
      idFromName: (name: string) => name,
      get: () => {
        stats.loads++;
        const kv = {
          get: (key: string) => storage.get(key),
          put: (key: string, value: unknown) => void storage.set(key, value),
        };
        return new PreviewStore({ storage: { kv } } as never, env as never);
      },
    },
  } as unknown as Env;
  return { env, stats };
};

type Options = { method?: string; token?: string | null; body?: string; headers?: Record<string, string> };

const send = (env: Env, path: string, { method = "GET", token = ADMIN, body, headers = {} }: Options = {}) =>
  worker.fetch(
    new Request(`https://feature-previews.example.workers.dev${path}`, {
      method,
      body: method === "GET" || method === "HEAD" ? undefined : body,
      headers: { ...(token === null ? {} : { authorization: `Bearer ${token}` }), ...headers },
    }) as Parameters<typeof worker.fetch>[0],
    env,
  );

const state = async (env: Env) => (await send(env, "/previews")).json();

const put = (env: Env, value: unknown) => send(env, "/previews", { method: "PUT", body: JSON.stringify(value) });

afterEach(() => vi.unstubAllGlobals());

describe("auth", () => {
  it.each([
    ["no authorization", { token: null }],
    ["a wrong token", { token: "nope" }],
    ["a token of another length", { token: `${READ}-and-more` }],
    ["the token without the bearer scheme", { token: null, headers: { authorization: READ } }],
  ])("rejects %s on every route", async (_, opts) => {
    const { env } = environment();
    for (const [method, path] of [
      ["GET", "/previews"],
      ["HEAD", "/previews"],
      ["PUT", "/previews"],
      ["POST", "/previews/f/*"],
      ["DELETE", "/previews/f/*"],
    ]) {
      expect((await send(env, path, { ...opts, method })).status).toBe(401);
    }
  });

  it("lets the read token read but nothing else", async () => {
    const { env } = environment();
    expect((await send(env, "/previews", { token: READ })).status).toBe(200);
    expect((await send(env, "/previews", { token: READ, method: "HEAD" })).status).toBe(200);
    for (const [method, path] of [
      ["PUT", "/previews"],
      ["POST", `/previews/f/${alice}`],
      ["DELETE", `/previews/f/${alice}`],
    ]) {
      const res = await send(env, path, { token: READ, method, body: "{}" });
      expect(res.status).toBe(403);
    }
    expect(await state(env)).toEqual({});
  });

  it("lets the admin token do everything", async () => {
    const { env } = environment();
    expect((await send(env, "/previews")).status).toBe(200);
    expect((await put(env, { f: [alice] })).status).toBe(200);
    expect((await send(env, `/previews/f/${bob}`, { method: "POST" })).status).toBe(200);
    expect((await send(env, `/previews/f/${bob}`, { method: "DELETE" })).status).toBe(200);
  });

  it.each([
    ["no tokens", {}, [READ, ADMIN, "undefined", ""]],
    ["no admin token", { FEATURE_PREVIEWS_TOKEN: READ }, [ADMIN, "undefined", ""]],
    ["no read token", { FEATURE_PREVIEWS_ADMIN_TOKEN: ADMIN }, [READ, "undefined", ""]],
  ])("fails closed with %s", async (_, tokens, guesses) => {
    const { env } = environment(tokens);
    for (const token of guesses) {
      for (const method of ["GET", "PUT", "POST", "DELETE"]) {
        const path = method === "GET" || method === "PUT" ? "/previews" : `/previews/f/${alice}`;
        expect((await send(env, path, { method, token, body: "{}" })).status).toBe(401);
      }
    }
  });

  it("does not let the admin token read when only the read token is set", async () => {
    const { env } = environment({ FEATURE_PREVIEWS_TOKEN: READ });
    expect((await send(env, "/previews", { token: ADMIN })).status).toBe(401);
  });
});

describe("routes", () => {
  it.each([
    ["/", "GET", 404],
    ["/previews/f", "GET", 404],
    ["/previews/f/g/h", "GET", 404],
    ["/previews", "POST", 405],
    ["/previews", "DELETE", 405],
    ["/previews/f/*", "GET", 405],
    ["/previews/f/*", "PUT", 405],
  ])("answers %s %s with %i", async (path, method, status) => {
    expect((await send(environment().env, path, { method })).status).toBe(status);
  });
});

describe("GET /previews", () => {
  it("defaults to an empty map", async () => {
    const res = await send(environment().env, "/previews");
    expect(res.status).toBe(200);
    expect(res.headers.get("content-type")).toBe("application/json");
    expect(res.headers.get("etag")).toMatch(/^"[0-9a-f]{32}"$/);
    await expect(res.json()).resolves.toEqual({});
  });

  it("answers 304 to a matching if-none-match and sends the body again once it changes", async () => {
    const { env } = environment();
    await put(env, { f: [alice] });
    const first = await send(env, "/previews", { token: READ });
    const etag = first.headers.get("etag")!;

    const same = await send(env, "/previews", { token: READ, headers: { "if-none-match": etag } });
    expect(same.status).toBe(304);
    expect(same.headers.get("etag")).toBe(etag);
    expect(await same.text()).toBe("");

    await send(env, `/previews/f/${bob}`, { method: "POST" });
    const changed = await send(env, "/previews", { token: READ, headers: { "if-none-match": etag } });
    expect(changed.status).toBe(200);
    expect(changed.headers.get("etag")).not.toBe(etag);
    await expect(changed.json()).resolves.toEqual({ f: [alice, bob] });
  });

  it.each([
    ["a weak validator", (etag: string) => `W/${etag}`, 304],
    ["a list containing it", (etag: string) => `"other", ${etag}`, 304],
    ["another etag", () => '"other"', 200],
  ])("handles %s", async (_, header, status) => {
    const { env } = environment();
    const etag = (await send(env, "/previews")).headers.get("etag")!;
    expect((await send(env, "/previews", { headers: { "if-none-match": header(etag) } })).status).toBe(status);
  });

  it("keeps the etag when a write changes nothing", async () => {
    const { env } = environment();
    await put(env, { f: [alice] });
    const etag = (await send(env, "/previews")).headers.get("etag");
    await send(env, `/previews/f/${alice}`, { method: "POST" });
    await put(env, { f: [alice, alice] });
    expect((await send(env, "/previews")).headers.get("etag")).toBe(etag);
  });

  it("does not authorize a 304 for a bad token", async () => {
    const { env } = environment();
    const etag = (await send(env, "/previews")).headers.get("etag")!;
    expect((await send(env, "/previews", { token: "nope", headers: { "if-none-match": etag } })).status).toBe(401);
  });
});

describe("POST /previews/:feature/:member", () => {
  it("adds a did, sorted and without duplicates", async () => {
    const { env } = environment();
    await send(env, `/previews/private-repos/${bob}`, { method: "POST" });
    await send(env, `/previews/private-repos/${alice}`, { method: "POST" });
    const res = await send(env, `/previews/private-repos/${bob}`, { method: "POST" });
    expect(res.status).toBe(200);
    await expect(res.json()).resolves.toEqual({
      feature: "private-repos",
      member: bob,
      did: bob,
      members: [alice, bob],
    });
    expect(await state(env)).toEqual({ "private-repos": [alice, bob] });
  });

  it("adds everyone", async () => {
    const { env } = environment();
    await send(env, `/previews/f/${alice}`, { method: "POST" });
    const res = await send(env, "/previews/f/*", { method: "POST" });
    await expect(res.json()).resolves.toEqual({ feature: "f", member: "*", did: "*", members: ["*", alice] });
  });

  it("accepts a percent-encoded did", async () => {
    const { env } = environment();
    const res = await send(env, `/previews/f/${encodeURIComponent(alice)}`, { method: "POST" });
    await expect(res.json()).resolves.toMatchObject({ did: alice });
  });

  it("works for a feature that shares a name with an object property", async () => {
    const { env } = environment();
    const res = await send(env, `/previews/constructor/${alice}`, { method: "POST" });
    await expect(res.json()).resolves.toMatchObject({ members: [alice] });
    expect(await state(env)).toEqual({ constructor: [alice] });
    const gone = await send(env, `/previews/constructor/${alice}`, { method: "DELETE" });
    await expect(gone.json()).resolves.toMatchObject({ members: [] });
    expect(await state(env)).toEqual({});
  });

  describe("handles", () => {
    const resolver = (response: () => Response | Promise<Response>) => {
      const fetch = vi.fn(async (_url: URL) => response());
      vi.stubGlobal("fetch", fetch);
      return fetch;
    };

    it("resolves a handle to its did", async () => {
      const fetch = resolver(() => Response.json({ did: alice }));
      const { env } = environment();
      const res = await send(env, "/previews/f/Ptr.Pet", { method: "POST" });
      expect(res.status).toBe(200);
      await expect(res.json()).resolves.toEqual({ feature: "f", member: "Ptr.Pet", did: alice, members: [alice] });
      expect(fetch.mock.calls[0][0].href).toBe("https://resolver.test/resolve?handle=ptr.pet");
    });

    it("resolves a handle to remove it", async () => {
      resolver(() => Response.json({ did: alice }));
      const { env } = environment();
      await put(env, { f: [alice, bob] });
      const res = await send(env, "/previews/f/ptr.pet", { method: "DELETE" });
      await expect(res.json()).resolves.toMatchObject({ did: alice, members: [bob] });
    });

    it("does not call the resolver for a did or *", async () => {
      const fetch = resolver(() => Response.json({ did: bob }));
      const { env } = environment();
      await send(env, `/previews/f/${alice}`, { method: "POST" });
      await send(env, "/previews/f/*", { method: "POST" });
      expect(fetch).not.toHaveBeenCalled();
    });

    it.each([
      ["an unknown handle", () => Response.json({ error: "InvalidRequest" }, { status: 400 }), 400],
      ["an answer that is not a did", () => Response.json({ did: "nope" }), 400],
      ["an answer that is *", () => Response.json({ did: "*" }), 400],
      ["an answer that is not json", () => new Response("<html>"), 400],
      ["a resolver error", () => new Response("down", { status: 503 }), 502],
      ["an unreachable resolver", () => Promise.reject(new Error("offline")), 502],
    ])("rejects %s without storing anything", async (_, response, status) => {
      resolver(response);
      const { env } = environment();
      expect((await send(env, "/previews/f/ptr.pet", { method: "POST" })).status).toBe(status);
      expect(await state(env)).toEqual({});
    });
  });

  it.each([
    ["a member that is neither", "/previews/f/not_a_member"],
    ["a malformed did", "/previews/f/did:plc:"],
    ["an uppercase did method", "/previews/f/did:PLC:alice"],
    ["a bad percent escape", "/previews/f/%E0%A4%A"],
    ["a feature with uppercase", `/previews/Private/${alice}`],
    ["a feature that starts with a dash", `/previews/-f/${alice}`],
    ["a feature that is too long", `/previews/${"a".repeat(65)}/${alice}`],
  ])("rejects %s", async (_, path) => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    const { env } = environment();
    const res = await send(env, path, { method: "POST" });
    expect(res.status).toBe(400);
    expect(fetch).not.toHaveBeenCalled();
    expect(await state(env)).toEqual({});
  });
});

describe("DELETE /previews/:feature/:member", () => {
  it("removes a member and drops the feature with its last one", async () => {
    const { env } = environment();
    await put(env, { f: [alice, bob], g: [alice] });
    const first = await send(env, `/previews/f/${alice}`, { method: "DELETE" });
    expect(first.status).toBe(200);
    await expect(first.json()).resolves.toEqual({ feature: "f", member: alice, did: alice, members: [bob] });
    expect(await state(env)).toEqual({ f: [bob], g: [alice] });

    await send(env, `/previews/f/${bob}`, { method: "DELETE" });
    expect(await state(env)).toEqual({ g: [alice] });
  });

  it("removes *", async () => {
    const { env } = environment();
    await put(env, { f: ["*", alice] });
    await send(env, "/previews/f/*", { method: "DELETE" });
    expect(await state(env)).toEqual({ f: [alice] });
  });

  it("is idempotent for members and features that are not there", async () => {
    const { env } = environment();
    await put(env, { f: [alice] });
    const etag = (await send(env, "/previews")).headers.get("etag");
    const res = await send(env, `/previews/f/${bob}`, { method: "DELETE" });
    await expect(res.json()).resolves.toMatchObject({ members: [alice] });
    expect((await send(env, `/previews/missing/${bob}`, { method: "DELETE" })).status).toBe(200);
    expect((await send(env, "/previews")).headers.get("etag")).toBe(etag);
  });

  it("rejects an invalid feature or member", async () => {
    const { env } = environment();
    expect((await send(env, `/previews/BAD/${alice}`, { method: "DELETE" })).status).toBe(400);
    expect((await send(env, "/previews/f/did:plc:", { method: "DELETE" })).status).toBe(400);
  });
});

describe("PUT /previews", () => {
  it("replaces the whole map, normalized", async () => {
    const { env } = environment();
    await put(env, { old: [alice] });
    const res = await put(env, { b: [bob, alice, bob], a: ["*"], empty: [] });
    expect(res.status).toBe(200);
    expect(res.headers.get("etag")).toBe((await send(env, "/previews")).headers.get("etag"));
    expect(await res.text()).toBe(`{"a":["*"],"b":["${alice}","${bob}"],"empty":[]}`);
    expect(await state(env)).toEqual({ a: ["*"], b: [alice, bob], empty: [] });
  });

  it("clears the map with {}", async () => {
    const { env } = environment();
    await put(env, { f: [alice] });
    await put(env, {});
    expect(await state(env)).toEqual({});
  });

  const full = Array.from({ length: 1872 }, (_, i) => `did:plc:${i.toString(36).padStart(24, "0")}`);

  it.each([
    ["invalid json", "{"],
    ["an empty body", ""],
    ["null", "null"],
    ["an array", "[]"],
    ["a string", '"did:plc:alice"'],
    ["members that are not an array", JSON.stringify({ f: alice })],
    ["a handle", JSON.stringify({ f: ["ptr.pet"] })],
    ["a non-string member", JSON.stringify({ f: [1] })],
    ["a null member", JSON.stringify({ f: [null] })],
    ["a bad did among good ones", JSON.stringify({ f: [alice, "did:plc:"] })],
    ["a bad feature name", JSON.stringify({ "Not A Feature": [alice] })],
    ["too many bytes", JSON.stringify({ f: [...full, ...full.map((did) => `${did}x`)] })],
    ["a body past the limit before it is parsed", " ".repeat(64 * 1024 + 1)],
  ])("rejects %s without touching the state", async (_, body) => {
    const { env } = environment();
    await put(env, { keep: [alice] });
    const etag = (await send(env, "/previews")).headers.get("etag");
    const res = await send(env, "/previews", { method: "PUT", body });
    expect(res.status).toBe(400);
    await expect(res.json()).resolves.toEqual({ error: expect.any(String) });
    expect(await state(env)).toEqual({ keep: [alice] });
    expect((await send(env, "/previews")).headers.get("etag")).toBe(etag);
  });

  it("accepts a map right under the limit and refuses an add that would pass it", async () => {
    const { env } = environment();
    expect((await put(env, { f: full })).status).toBe(200);
    const res = await send(env, `/previews/f/${alice}`, { method: "POST" });
    expect(res.status).toBe(400);
    expect(((await state(env)) as { f: string[] }).f).toHaveLength(full.length);
  });
});

describe("persistence", () => {
  it("reads writes back through a fresh durable object", async () => {
    const { env, stats } = environment();
    await put(env, { f: [alice] });
    await send(env, `/previews/g/${bob}`, { method: "POST" });
    const before = stats.loads;
    expect(await state(env)).toEqual({ f: [alice], g: [bob] });
    expect(stats.loads).toBeGreaterThan(before);
  });
});
