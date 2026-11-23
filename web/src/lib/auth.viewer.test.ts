import type { Did } from "@atcute/lexicons/syntax";
import type { Session } from "@atcute/oauth-browser-client";
import {
	finalizeAuthorization,
	getSession,
	listStoredSessions
} from "@atcute/oauth-browser-client";
import { ClientResponseError } from "@atcute/client";
import fc from "fast-check";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { jsonGet } from "#lib/api/_request.ts";
import { cached, clear } from "#lib/api/cache.ts";
import { createBobbinClient, sendViewerCookie } from "#lib/api/client.ts";
import { createAuth, type Auth } from "#lib/auth.svelte.ts";
import { restoreViewerCookie } from "#lib/auth/viewer.ts";
import { viewerClaims, type ViewerClaims } from "#lib/server/viewer.ts";
import { regressions } from "#lib/testing/pbt.ts";
import type { Fetch } from "#lib/fetch.ts";
import { DELETE, POST } from "#routes/_internal/viewer/+server.ts";

vi.mock("$app/env", async (original) => ({
	...(await original<typeof import("$app/env")>()),
	browser: true
}));

vi.mock("@atcute/oauth-browser-client", async (importOriginal) => {
	const mod = await importOriginal<Record<string, unknown>>();
	class MockOAuthUserAgent {
		readonly sub: string;
		getSession = vi.fn(async () => this.session);
		signOut = vi.fn(async () => {});
		constructor(readonly session: { info: { sub: string } }) {
			this.sub = session.info.sub;
		}
	}
	return {
		...mod,
		OAuthUserAgent: MockOAuthUserAgent,
		configureOAuth: vi.fn(),
		getSession: vi.fn(),
		finalizeAuthorization: vi.fn(),
		listStoredSessions: vi.fn(() => []),
		deleteStoredSession: vi.fn()
	};
});

// the pds token names who it is for, the fakes below read it back
vi.mock("#lib/auth/agent.ts", async (original) => ({
	...(await original<typeof import("#lib/auth/agent.ts")>()),
	mintServiceAuth: vi.fn(async (agent: { sub: string }, { lxm }: { lxm: string }) => {
		network.mints.push(lxm);
		if (network.pdsRefuses)
			throw new ClientResponseError({
				status: 403,
				headers: new Headers(),
				data: { error: "ScopeMissingError" }
			});
		return agent.sub;
	})
}));

vi.mock("#lib/server/config.ts", () => ({
	getConfig: () => ({ bobbinUrl: "https://bobbin.test" })
}));

vi.mock("#lib/auth/orgSessions.ts", () => ({
	revokeOrgSessionsFor: vi.fn(async () => {}),
	revokeAllOrgSessions: vi.fn(async () => {})
}));

const bobbinUrl = "https://bobbin.test";
const alice = "did:plc:alice" as Did;
const bob = "did:plc:bob" as Did;
const hour = 3600_000;
const viewerFor = (did: Did, issuedAt = Date.now()): ViewerClaims => ({
	did,
	issuedAt,
	expiresAt: issuedAt + 2 * hour
});

const viewerJwt = (sub: Did, issuedAt: number, expiresAt: number) =>
	[{ alg: "ES256K" }, { sub, iat: issuedAt / 1000, exp: expiresAt / 1000 }]
		.map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
		.concat("sig")
		.join(".");

const webCookies = { set: vi.fn(), delete: vi.fn() };

const network = {
	pdsRefuses: false,
	mints: [] as string[],
	webRefuses: false,
	bobbinRefuses: false,
	// a 5xx, which says nothing about grants
	down: false,
	// every call fails before it reaches anyone
	offline: false,
	// bobbin's calls fail the same way, as a credentialed call against a `*` answer does
	bobbinOffline: false,
	// bobbin takes calls and never answers
	hang: false,
	hung: 0,
	// how far this browser's clock runs ahead of bobbin's
	skew: 0,
	gate: null as Promise<void> | null,
	web: [] as string[],
	sessions: [] as string[],
	bobbinCookie: null as { did: string; expiresAt: number } | null,
	ended: [] as string[]
};

const fakeFetch = async (input: RequestInfo | URL, init?: RequestInit) => {
	const request = new Request(
		new URL(String(input instanceof Request ? input.url : input), "https://web.test"),
		init
	);
	const path = new URL(request.url).pathname;
	if (network.offline) throw new TypeError("Failed to fetch");
	if (network.bobbinOffline && request.url.startsWith(bobbinUrl))
		throw new TypeError("Failed to fetch");
	if (path === "/_internal/viewer") {
		// a browser marks its own same-origin calls
		request.headers.set("sec-fetch-site", "same-origin");
		const event = { request, url: new URL(request.url), cookies: webCookies, fetch: fakeFetch };
		const handler = request.method === "POST" ? POST : DELETE;
		const response = await handler(event as unknown as Parameters<typeof POST>[0]);
		if (request.method === "DELETE" && response.ok) network.ended.push("web");
		return response;
	}
	if (path === "/xrpc/org.tangled.temp.viewer.createToken") {
		const did = request.headers.get("authorization")!.replace("Bearer ", "") as Did;
		network.web.push(did);
		if (network.down) return Response.json({ error: "Unavailable" }, { status: 502 });
		if (network.webRefuses) return Response.json({ error: "Forbidden" }, { status: 403 });
		const { issuedAt, expiresAt } = viewerFor(did, Date.now() - network.skew);
		const token = viewerJwt(did, issuedAt, expiresAt);
		return Response.json({ token, expiresAt: new Date(expiresAt).toISOString() });
	}
	if (path === "/xrpc/org.tangled.temp.viewer.createSession") {
		await network.gate;
		const did = request.headers.get("authorization")!.replace("Bearer ", "");
		network.sessions.push(did);
		if (network.down) return Response.json({ error: "Unavailable" }, { status: 502 });
		if (network.bobbinRefuses)
			return Response.json({ error: "InvalidRequest" }, { status: 400 });
		const expiresAt = Date.now() - network.skew + 2 * hour;
		network.bobbinCookie = { did, expiresAt };
		return Response.json({ expiresAt: new Date(expiresAt).toISOString() });
	}
	if (path === "/xrpc/blue.microcosm.identity.resolveMiniDoc") {
		const did = new URL(request.url).searchParams.get("identifier");
		return Response.json({ did, handle: did === bob ? "bob.test" : "alice.test" });
	}
	if (path === "/xrpc/org.tangled.temp.viewer.deleteSession") {
		if (network.hang) {
			network.hung++;
			await new Promise((_, reject) =>
				request.signal.addEventListener("abort", () => reject(request.signal.reason))
			);
		}
		network.bobbinCookie = null;
		network.ended.push("bobbin");
		return Response.json({});
	}
	return new Response(null, { status: 404 });
};

const credentialsOnARead = async () => {
	const fetch = vi.fn<Fetch>(async () => Response.json({}));
	await jsonGet(createBobbinClient({ serviceUrl: bobbinUrl, fetch }), "sh.tangled.x");
	return fetch.mock.calls[0][1]?.credentials;
};

const listeners = new Map<string, (event: unknown) => void>();
const reload = vi.fn();
let storage: Map<string, string>;

const reset = () => {
	clear();
	vi.clearAllMocks();
	Object.assign(network, {
		pdsRefuses: false,
		mints: [],
		webRefuses: false,
		bobbinRefuses: false,
		down: false,
		offline: false,
		bobbinOffline: false,
		hang: false,
		hung: 0,
		skew: 0,
		gate: null,
		web: [],
		sessions: [],
		bobbinCookie: null,
		ended: []
	});
	listeners.clear();
	const fakeStorage = (map: Map<string, string>) => ({
		getItem: (key: string) => map.get(key) ?? null,
		setItem: (key: string, value: string) => map.set(key, value),
		removeItem: (key: string) => map.delete(key)
	});
	storage = new Map();
	vi.stubGlobal("localStorage", fakeStorage(storage));
	vi.stubGlobal("sessionStorage", fakeStorage(new Map()));
	vi.stubGlobal("document", { cookie: "" });
	vi.stubGlobal("location", { protocol: "https:", pathname: "/", search: "", reload });
	vi.stubGlobal("window", {
		addEventListener: (type: string, listener: (event: unknown) => void) =>
			listeners.set(type, listener)
	});
	vi.stubGlobal("fetch", vi.fn(fakeFetch));
	vi.mocked(getSession).mockImplementation(
		async (did) => ({ info: { sub: did } }) as unknown as Session
	);
	vi.mocked(listStoredSessions).mockReturnValue([alice, bob]);
};

beforeEach(reset);

const pages: Auth[] = [];

// a profile still loading writes to localStorage once it lands
afterEach(async () => {
	await vi.waitFor(() =>
		expect(pages.filter((auth) => auth.state.kind === "profile-loading")).toEqual([])
	);
	pages.length = 0;
	vi.unstubAllGlobals();
	vi.useRealTimers();
});

const page = (
	viewer: ViewerClaims | null,
	seed: { did: Did; handle: string } | null = { did: alice, handle: "alice.test" }
) => {
	const auth = createAuth(bobbinUrl, seed, { initialViewer: viewer });
	pages.push(auth);
	return auth;
};

// the first page signs in, the next one comes with whatever cookies that left
const signIn = async () => {
	const auth = page(null);
	await auth.refresh();
	await vi.waitFor(() => expect(network.sessions.length + network.web.length).toBe(2));
	return auth;
};

const signInAs = (auth: Auth, did: Did) => {
	vi.mocked(finalizeAuthorization).mockResolvedValue({
		session: { info: { sub: did } },
		state: null
	} as unknown as Awaited<ReturnType<typeof finalizeAuthorization>>);
	return auth.completePendingSignIn("#state=s&code=c");
};

const viewerSettled = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("browserAuthReady", () => {
	it("hands a full load's early browser loads the auth once the layout builds it", async () => {
		vi.resetModules();
		const fresh = await import("#lib/auth.svelte.ts");
		const ready = fresh.browserAuthReady();
		const auth = fresh.createAuth(bobbinUrl, null);
		expect(await ready).toBe(auth);
		expect(await fresh.browserAuthReady()).toBe(auth);
	});
});

describe("the viewer cookies", () => {
	it("are both set at sign in and the browser's reads send bobbin's", async () => {
		await signIn();
		await vi.waitFor(async () => expect(await credentialsOnARead()).toBe("include"));
		expect([network.web, network.sessions]).toEqual([[alice], [alice]]);
	});

	it("go to bobbin from the first read of the next page", async () => {
		await signIn();
		page(viewerFor(alice));
		expect(await credentialsOnARead()).toBe("include");
	});

	it("aren't minted again while they're fresh", async () => {
		await signIn();
		await page(viewerFor(alice)).refresh();
		await Promise.resolve();
		expect([network.web, network.sessions]).toEqual([[alice], [alice]]);
	});

	it("restore before auth only when the stored viewer matches the active account", async () => {
		sendViewerCookie(null);
		restoreViewerCookie();
		expect(await credentialsOnARead()).toBeUndefined();

		await signIn();
		sendViewerCookie(null);
		restoreViewerCookie();
		expect(await credentialsOnARead()).toBe("include");

		sendViewerCookie(null);
		storage.set("tangled.currentDid", bob);
		restoreViewerCookie();
		expect(await credentialsOnARead()).toBeUndefined();
	});

	it("refresh the page once when a restore mints them after it rendered without", async () => {
		const reloadData = vi.fn();
		await page(null).refresh(reloadData);
		await vi.waitFor(() => expect(reloadData).toHaveBeenCalledOnce());
	});

	it("don't refresh the page when it rendered with them", async () => {
		await signIn();
		const reloadData = vi.fn();
		await page(viewerFor(alice)).refresh(reloadData);
		await viewerSettled();
		expect(reloadData).not.toHaveBeenCalled();
	});

	it("don't refresh the page when nothing could be minted", async () => {
		network.pdsRefuses = true;
		const reloadData = vi.fn();
		await page(null).refresh(reloadData);
		await vi.waitFor(() => expect(network.mints).toHaveLength(2));
		await viewerSettled();
		expect(reloadData).not.toHaveBeenCalled();
	});

	it("don't refresh the page again on a renewal", async () => {
		vi.useFakeTimers();
		const reloadData = vi.fn();
		await page(null).refresh(reloadData);
		await vi.waitFor(() => expect(reloadData).toHaveBeenCalledOnce());
		await vi.advanceTimersByTimeAsync(hour + 1000);
		expect(network.sessions).toEqual([alice, alice]);
		expect(reloadData).toHaveBeenCalledOnce();
	});

	it("stay off on the next page when bobbin refused its half", async () => {
		network.bobbinRefuses = true;
		await signIn();
		page(viewerFor(alice));
		expect(await credentialsOnARead()).toBeUndefined();
	});

	it("keep bobbin's half when the web refuses", async () => {
		network.webRefuses = true;
		await signIn();
		await vi.waitFor(async () => expect(await credentialsOnARead()).toBe("include"));
		expect(network.sessions).toEqual([alice]);
	});

	it("aren't asked for again in this tab after the pds refused, until the next sign in", async () => {
		network.pdsRefuses = true;
		await page(null).refresh();
		await vi.waitFor(() => expect(network.mints).toHaveLength(2));
		await page(null).refresh();
		await page(null).refresh();
		await Promise.resolve();
		expect(network.mints).toHaveLength(2);

		network.pdsRefuses = false;
		await signInAs(page(null), alice);
		expect(network.mints).toHaveLength(4);
		expect(await credentialsOnARead()).toBe("include");
	});

	it("aren't asked of bobbin again in this tab after it refused, but the web's still renews", async () => {
		network.bobbinRefuses = true;
		await signIn();
		await page(null).refresh();
		await vi.waitFor(() => expect(network.web).toEqual([alice, alice]));
		expect(network.sessions).toEqual([alice]);
	});

	it("stay refused for an account after a switch away and back, which brings no grants", async () => {
		network.pdsRefuses = true;
		const auth = page(null);
		await auth.refresh();
		await auth.switchAccount(bob);
		const minted = network.mints.length;
		await auth.switchAccount(alice);
		expect(network.mints).toHaveLength(minted);
	});

	it("are asked for again on the next page after a failure that wasn't a refusal", async () => {
		network.down = true;
		await page(null).refresh();
		await vi.waitFor(() => expect(network.web).toEqual([alice]));
		network.down = false;
		await page(null).refresh();
		await vi.waitFor(() => expect(network.sessions).toEqual([alice, alice]));
		expect(network.web).toEqual([alice, alice]);
	});

	it("stay on when a renewal fails without a refusal", async () => {
		vi.useFakeTimers();
		await signIn();
		network.down = true;
		await vi.advanceTimersByTimeAsync(hour + 1000);
		expect(network.sessions).toEqual([alice, alice]);
		expect(await credentialsOnARead()).toBe("include");
	});

	it("stay off on a page whose bobbin cookie names another account", async () => {
		await signIn();
		page(viewerFor(alice), { did: bob, handle: "bob.test" });
		expect(await credentialsOnARead()).toBeUndefined();
	});

	it("follow a switch before it returns, and stay off while they move", async () => {
		const auth = await signIn();
		const gate = Promise.withResolvers<void>();
		network.gate = gate.promise;

		const switching = auth.switchAccount(bob);
		await vi.waitFor(() => expect(network.web).toEqual([alice, bob]));
		expect(await credentialsOnARead()).toBeUndefined();
		let done = false;
		void switching.then(() => (done = true));
		await Promise.resolve();
		expect(done).toBe(false);

		gate.resolve();
		await expect(switching).resolves.toBe(true);
		expect(network.sessions).toEqual([alice, bob]);
		expect(await credentialsOnARead()).toBe("include");
	});

	it.each(["switch", "sign out"])(
		"stops sending the old cookie on %s during a renewal",
		async (action) => {
			vi.useFakeTimers();
			const auth = await signIn();
			const held = Promise.withResolvers<void>();
			network.gate = held.promise;
			await vi.advanceTimersByTimeAsync(hour + 1000);
			const next = action === "switch" ? bob : null;
			if (!next) vi.mocked(listStoredSessions).mockReturnValue([]);
			const transition = next ? auth.switchAccount(next) : auth.signOut();
			await vi.waitFor(() => expect(auth.currentDid).toBe(next));
			const during = await credentialsOnARead();
			held.resolve();
			await transition;
			expect(during).toBeUndefined();
		}
	);

	it("keeps cookie ownership through queued account changes and restores only live cookies", async () => {
		vi.useFakeTimers();
		const actions = fc.array(fc.constantFrom(bob, alice, null), { minLength: 1, maxLength: 6 });
		await regressions("src/lib/auth.viewer.pbt.regressions").run(
			fc.asyncProperty(actions, fc.integer({ min: -1, max: 1 }), async (steps, offset) => {
				reset();
				const auth = createAuth(bobbinUrl, null);
				await signInAs(auth, alice);
				const held = Promise.withResolvers<void>();
				const pending: Promise<unknown>[] = [];
				network.gate = held.promise;
				await vi.advanceTimersByTimeAsync(hour + 1000);
				try {
					for (const next of steps) {
						vi.mocked(listStoredSessions).mockReturnValue(next ? [alice, bob] : []);
						pending.push(
							!next
								? auth.signOut()
								: auth.currentDid
									? auth.switchAccount(next)
									: signInAs(auth, next)
						);
						await vi.advanceTimersByTimeAsync(0);
						expect(auth.currentDid).toBe(next);
						if (next !== alice) expect(await credentialsOnARead()).toBeUndefined();
					}
				} finally {
					held.resolve();
					await Promise.all(pending);
					await vi.advanceTimersByTimeAsync(0);
					vi.clearAllTimers();
				}

				const owner = steps.at(-1);
				const lastSet = webCookies.set.mock.invocationCallOrder.at(-1) ?? 0;
				const lastDelete = webCookies.delete.mock.invocationCallOrder.at(-1) ?? 0;
				expect(lastSet > lastDelete).toBe(owner !== null);
				expect(network.bobbinCookie?.did ?? null).toBe(owner);
				const cookie = { httpOnly: true, secure: true, sameSite: "lax", path: "/" };
				if (owner) {
					expect(webCookies.set).toHaveBeenLastCalledWith(
						"__Host-tangled.viewer",
						expect.any(String),
						{ ...cookie, maxAge: (2 * hour) / 1000 }
					);
					expect(viewerClaims(webCookies.set.mock.lastCall?.[1])?.did).toBe(owner);
					vi.setSystemTime(network.bobbinCookie!.expiresAt + offset);
				} else {
					expect(webCookies.delete).toHaveBeenLastCalledWith("__Host-tangled.viewer", {
						...cookie,
						maxAge: 0
					});
				}
				sendViewerCookie(null);
				restoreViewerCookie();
				expect(await credentialsOnARead()).toBe(
					owner && offset < 0 ? "include" : undefined
				);
			})
		);
	});

	it("are renewed halfway through their life", async () => {
		vi.useFakeTimers();
		await signIn();
		await vi.advanceTimersByTimeAsync(hour - 1000);
		expect(network.sessions).toEqual([alice]);
		// the two halves come due a moment apart, the second waits out the floor
		await vi.advanceTimersByTimeAsync(62_000);
		expect([network.web, network.sessions]).toEqual([
			[alice, alice],
			[alice, alice]
		]);
	});

	it("wait a while to renew when this clock runs far ahead of bobbin's", async () => {
		vi.useFakeTimers();
		network.skew = 1.5 * hour;
		await signIn();
		await vi.advanceTimersByTimeAsync(10_000);
		expect(network.web).toEqual([alice]);
	});

	it("are cleared at sign out before it returns", async () => {
		const auth = await signIn();
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await auth.signOut();
		expect(network.ended.sort()).toEqual(["bobbin", "web"]);
		expect(await credentialsOnARead()).toBeUndefined();
		page(viewerFor(alice));
		expect(await credentialsOnARead()).toBeUndefined();
	});

	it("aren't cleared on a signed-out page load that knows of none", async () => {
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await page(null, null).refresh();
		await new Promise((resolve) => setTimeout(resolve, 50));
		expect(globalThis.fetch).not.toHaveBeenCalled();
	});

	it("are cleared on a signed-out page load that came with one", async () => {
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await page(viewerFor(alice), null).refresh();
		await vi.waitFor(() => expect(network.ended.sort()).toEqual(["bobbin", "web"]));
	});

	it("stay on in a later page after a renewal was refused while the cookie still lives", async () => {
		vi.useFakeTimers();
		await signIn();
		network.bobbinRefuses = true;
		await vi.advanceTimersByTimeAsync(hour + 1000);
		await page(null).refresh();
		await vi.advanceTimersByTimeAsync(1000);
		expect(await credentialsOnARead()).toBe("include");
	});

	it("are cleared even when the tab lost track of them", async () => {
		const auth = page(null);
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await auth.signOut();
		expect(network.ended.sort()).toEqual(["bobbin", "web"]);
	});

	it("of the account signed out of are cleared when the next account's mint is refused", async () => {
		const auth = await signIn();
		network.pdsRefuses = true;
		vi.mocked(listStoredSessions).mockReturnValue([bob]);
		await auth.removeAccount(alice);
		expect(network.ended.sort()).toEqual(["bobbin", "web"]);
	});

	it("are cleared on the next page load when sign out couldn't reach anyone", async () => {
		const auth = await signIn();
		network.offline = true;
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await auth.signOut();
		network.offline = false;
		expect(network.ended).toEqual([]);
		page(null);
		await vi.waitFor(() => expect(network.ended.sort()).toEqual(["bobbin", "web"]));
	});

	it("owe bobbin nothing at sign out when bobbin never set its half", async () => {
		network.bobbinRefuses = true;
		const auth = await signIn();
		network.bobbinOffline = true;
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await auth.signOut();
		const [ended, mints] = [[...network.ended], network.mints.length];
		page(null);
		await new Promise((resolve) => setTimeout(resolve, 50));
		expect([network.ended, network.mints.length]).toEqual([ended, mints]);
	});

	it("retry only bobbin's clear on the next page load when only bobbin was unreachable", async () => {
		const auth = await signIn();
		network.bobbinOffline = true;
		vi.mocked(listStoredSessions).mockReturnValue([]);
		await auth.signOut();
		expect(network.ended).toEqual(["web"]);
		network.bobbinOffline = false;
		page(null);
		await vi.waitFor(() => expect(network.ended).toEqual(["web", "bobbin"]));
	});

	it("owe their clear as soon as a sign out is asked for, before an earlier renewal is done", async () => {
		vi.useFakeTimers();
		const auth = await signIn();
		const held = Promise.withResolvers<void>();
		network.gate = held.promise;
		await vi.advanceTimersByTimeAsync(hour + 1000);
		vi.mocked(listStoredSessions).mockReturnValue([]);
		const out = auth.signOut();
		await vi.advanceTimersByTimeAsync(10);
		expect(storage.get("tangled.viewerClears")).toBeDefined();
		held.resolve();
		await out;
	});

	it("let sign out return when bobbin never answers", async () => {
		const auth = await signIn();
		network.hang = true;
		const timeout = new AbortController();
		const spy = vi.spyOn(AbortSignal, "timeout").mockReturnValue(timeout.signal);
		vi.mocked(listStoredSessions).mockReturnValue([]);
		const out = auth.signOut();
		await vi.waitFor(() => expect(network.hung).toBe(1));
		timeout.abort(new DOMException("timed out", "TimeoutError"));
		await expect(out).resolves.toBeUndefined();
		spy.mockRestore();
	});

	it.each([
		["switches accounts", bob],
		["signs out", null]
	])("are dropped and the page reloads when another tab %s", async (_, newValue) => {
		await signIn();
		listeners.get("storage")?.({ key: "tangled.currentDid", newValue });
		expect(await credentialsOnARead()).toBeUndefined();
		expect(reload).toHaveBeenCalledOnce();
	});

	it("stay when another tab writes the same account", async () => {
		await signIn();
		listeners.get("storage")?.({ key: "tangled.currentDid", newValue: alice });
		expect(reload).not.toHaveBeenCalled();
	});
});

describe("account changes", () => {
	it.each(["sign out", "switch account"])("discards cached values on %s", async (action) => {
		const auth = await signIn();
		const read = (value: string) => cached("repo-list", 30_000, async () => value);
		await read("Alice's private repo");
		if (action === "sign out") {
			vi.mocked(listStoredSessions).mockReturnValue([]);
			await auth.signOut();
		} else {
			expect(await auth.switchAccount(bob)).toBe(true);
		}
		expect(await read("empty list")).toBe("empty list");
	});

	it("does not cache a response that arrives after an account switch", async () => {
		const auth = await signIn();
		const response = Promise.withResolvers<string>();
		const pending = cached("repo-list", 30_000, () => response.promise);
		expect(await auth.switchAccount(bob)).toBe(true);
		response.resolve("Alice's private repo");
		await pending;
		expect(await cached("repo-list", 30_000, async () => "Bob's repos")).toBe("Bob's repos");
	});
});
