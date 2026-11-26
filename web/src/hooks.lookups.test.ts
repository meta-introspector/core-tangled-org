import { AsyncLocalStorage } from "node:async_hooks";
import fc from "fast-check";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ClientResponseError, createBobbinClient } from "#lib/api/client.ts";
import { lookups } from "#lib/api/lookupCache.ts";
import { resolveActor } from "#lib/api/actorIdentity.ts";
import { startLookups } from "#lib/server/lookupEvents.ts";
import { regressions } from "#lib/testing/pbt.ts";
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
const actor = { did: alice, handle: "alice.test" };
const viewerJwt = (sub: string) =>
	[{ alg: "ES256K" }, { sub, iat: 1_700_000_000, exp: 4_000_000_000 }]
		.map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
		.concat("sig")
		.join(".");

// bobbin shows alice's private repo to alice and nobody else
const bobbin = async (request: Request) => {
	const name = new URL(request.url).searchParams.get("name");
	if (name === "open")
		return Response.json({
			actor,
			repo: {
				uri: "at://did:plc:openrepo/org.tangled.repo.declaration/self",
				value: { declaration: { name, owner: alice } }
			}
		});
	if (request.headers.get("x-tangled-viewer") !== viewerJwt(alice)) {
		return Response.json({ error: "RecordNotFound" }, { status: 404 });
	}
	return Response.json(
		{
			actor,
			repo: {
				uri: `at://${repoDid}/org.tangled.repo.declaration/self`,
				value: { declaration: { name: "secret", owner: alice }, visibility: "private" }
			}
		},
		{ headers: { "cache-control": "no-store" } }
	);
};

const signedIn = (did: string, viewer = did) => ({
	"__Host-tangled.viewer": viewerJwt(viewer),
	"__Host-tangled.currentDid": did
});

// one page request on the server, resolving the repo the way the repo layout does
const resolveAs = (cookies: Record<string, string>, name = "secret", upstream = bobbin) => {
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
				fetch: upstream
			} as unknown as Parameters<typeof handleFetch>[0])
	});
	return store.run(event, () =>
		resolveActor(ctx, alice, name)
			.then(({ repo }) => repo)
			.catch((cause) => {
				if (cause instanceof ClientResponseError && cause.status === 404) return null;
				throw cause;
			})
	);
};

beforeEach(() => {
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
	it("keeps each concurrent lookup in its own viewer scope", async () => {
		const visitors = [
			{ cookies: signedIn(alice), expected: alice },
			{ cookies: signedIn(bob), expected: bob },
			{ cookies: signedIn(bob, alice), expected: null },
			{ cookies: { "__Host-tangled.viewer": viewerJwt(alice) }, expected: null }
		];
		const indices = visitors.map((_, index) => index);
		const order = fc.shuffledSubarray(indices, {
			minLength: indices.length,
			maxLength: indices.length
		});
		await regressions("src/hooks.lookups.pbt.regressions").run(
			fc.asyncProperty(order, order, async (start, finish) => {
				lookups.clear();
				const gates = visitors.map(() => Promise.withResolvers<void>());
				const readers = start.map((index) => {
					const { cookies, expected } = visitors[index];
					const upstream = vi.fn(async (request: Request) => {
						await gates[index].promise;
						return bobbin(request);
					});
					return {
						index,
						expected,
						upstream,
						result: resolveAs(cookies, "secret", upstream)
					};
				});
				await new Promise(setImmediate);
				for (const index of finish) {
					gates[index].resolve();
					await new Promise(setImmediate);
				}
				await Promise.all(
					readers.map(async ({ index, expected, upstream, result }) => {
						const view = await result;
						expect(view?.uri, `visitor ${index} lookup`).toBe(
							expected === alice
								? `at://${repoDid}/org.tangled.repo.declaration/self`
								: undefined
						);
						if (expected) expect(upstream).toHaveBeenCalledOnce();
						for (const [request] of upstream.mock.calls) {
							expect(
								request.headers.get("x-tangled-viewer"),
								`visitor ${index} wire viewer`
							).toBe(expected ? viewerJwt(expected) : null);
						}
					})
				);
			})
		);
	});

	it("leaves a public repo looked up without a viewer shared with everyone", async () => {
		await resolveAs({}, "open");
		const hits = lookups.stats.hits;
		await resolveAs({}, "open");
		await resolveAs(signedIn(alice), "open");
		expect(lookups.stats.hits).toBe(hits + 2);
	});
});
