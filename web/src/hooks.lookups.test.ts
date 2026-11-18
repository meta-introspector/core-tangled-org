import { AsyncLocalStorage } from "node:async_hooks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createBobbinClient } from "#lib/api/client.ts";
import { lookups } from "#lib/api/lookupCache.ts";
import { resolveRepoByName } from "#lib/api/repo.ts";
import { startLookups } from "#lib/server/lookupEvents.ts";
import { handleFetch } from "./hooks.server";

const requests = vi.hoisted(() => ({ store: undefined as unknown }));
vi.mock("$app/server", () => ({
	getRequestEvent: () => {
		const event = (requests.store as AsyncLocalStorage<unknown>).getStore();
		if (!event) throw new Error("not in a request");
		return event;
	}
}));
vi.mock("#lib/server/config.ts", () => ({
	getConfig: () => ({ bobbinUrl: "https://bobbin.test", upstreamTimeoutMs: 0 })
}));

const store = new AsyncLocalStorage<unknown>();
requests.store = store;

const alice = "did:plc:alice";
const bob = "did:plc:bob";
const repoDid = "did:plc:secretrepo";
const viewerJwt = (sub: string) =>
	[{ alg: "ES256K" }, { sub, iat: 1_700_000_000, exp: 4_000_000_000 }]
		.map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
		.concat("sig")
		.join(".");

// bobbin shows alice's private repo to alice and nobody else
let gate: Promise<void> | undefined;
let strangerGate: Promise<void> | undefined;
const bobbin = async (request: Request) => {
	const name = new URL(request.url).searchParams.get("name");
	if (name === "open")
		return Response.json({
			uri: "at://did:plc:openrepo/org.tangled.repo.declaration/self",
			value: { declaration: { name, owner: alice } }
		});
	if (request.headers.get("x-tangled-viewer") !== viewerJwt(alice)) {
		await strangerGate;
		return Response.json({ error: "RecordNotFound" }, { status: 404 });
	}
	await gate;
	return Response.json(
		{
			uri: `at://${repoDid}/org.tangled.repo.declaration/self`,
			value: { declaration: { name: "secret", owner: alice }, visibility: "private" }
		},
		{ headers: { "cache-control": "no-store" } }
	);
};

const signedIn = (did: string) => ({
	"__Host-tangled.viewer": viewerJwt(did),
	"__Host-tangled.currentDid": did
});

// one page request on the server, resolving the repo the way the repo layout does
const resolveAs = (cookies: Record<string, string>, name = "secret") => {
	const event = {
		cookies: { get: (name: string) => cookies[name] },
		locals: {},
		url: new URL("https://tangled.test/alice/secret"),
		request: new Request("https://tangled.test/alice/secret")
	};
	const ctx = createBobbinClient({
		serviceUrl: "https://bobbin.test",
		fetch: async (input, init) =>
			handleFetch({
				event,
				request: new Request(input instanceof Request ? input : String(input), init),
				fetch: bobbin
			} as unknown as Parameters<typeof handleFetch>[0])
	});
	return store.run(event, () => resolveRepoByName(ctx, alice, name));
};

beforeEach(() => {
	gate = strangerGate = undefined;
	vi.stubGlobal(
		"WebSocket",
		class {
			close() {}
		}
	);
	startLookups({ lookupCacheTtlMs: 60_000, hydrantSubscribeUrl: "wss://hydrant.test/subscribe" });
});

afterEach(() => {
	lookups.configure(0);
	vi.unstubAllGlobals();
});

describe("a private repo the server looked up for its owner", () => {
	it("stays hers once her page has loaded", async () => {
		expect((await resolveAs(signedIn(alice)))?.uri).toContain(repoDid);
		expect(await resolveAs({})).toBeNull();
		expect(await resolveAs(signedIn(bob))).toBeNull();
	});

	it("stays hers while her page is still loading", async () => {
		const open = Promise.withResolvers<void>();
		gate = open.promise;
		const hers = resolveAs(signedIn(alice));
		const strangers = Promise.all([resolveAs({}), resolveAs(signedIn(bob))]);
		open.resolve();
		expect((await hers)?.uri).toContain(repoDid);
		expect(await strangers).toEqual([null, null]);
	});

	it("stays hers while a stranger's lookup of it is still loading", async () => {
		const open = Promise.withResolvers<void>();
		strangerGate = open.promise;
		const strangers = resolveAs({});
		const hers = resolveAs(signedIn(alice));
		open.resolve();
		expect((await hers)?.uri).toBe(`at://${repoDid}/org.tangled.repo.declaration/self`);
		expect(await strangers).toBeNull();
	});

	it("leaves a public repo looked up without a viewer shared with everyone", async () => {
		await resolveAs({}, "open");
		const hits = lookups.stats.hits;
		await resolveAs({}, "open");
		await resolveAs(signedIn(alice), "open");
		expect(lookups.stats.hits).toBe(hits + 2);
	});
});
