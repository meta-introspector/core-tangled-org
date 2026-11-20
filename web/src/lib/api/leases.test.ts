import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Preferences } from "#lib/api/preferences.ts";
import {
	knowKnots,
	leaseOnce,
	nextDue,
	privateKnotChanges,
	refreshLeases,
	remember,
	type Held
} from "#lib/api/leases.ts";
import { knotOf } from "#lib/api/syntax.ts";
import metadata from "#lib/oauth-client-metadata.ts";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const now = Date.parse("2026-11-18T12:00:00Z");
const REFRESH = "org.tangled.space.refreshLease";
const LIST = "org.tangled.space.listSpaces";

const agentWith = (scope = metadata.scope) => {
	const handle = vi.fn(async (_path: string, _init?: RequestInit) =>
		Response.json({ token: "service-auth-jwt" })
	);
	const agent = { sub: "did:plc:alice", session: { token: { scope } }, handle };
	return { agent: agent as unknown as OAuthUserAgent, handle };
};

const minted = (handle: ReturnType<typeof agentWith>["handle"]) =>
	handle.mock.calls.map(([path]) => {
		const params = new URL(path, "https://pds.test").searchParams;
		return { aud: params.get("aud"), lxm: params.get("lxm") };
	});

type Answer = (url: URL, init?: RequestInit) => Response;
const knotAnswers = (answer: Answer) => {
	const fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) =>
		answer(new URL(String(input)), init)
	);
	vi.stubGlobal("fetch", fetch);
	return fetch;
};

const leased = (expiresAt: number) =>
	Response.json({
		leases: [{ indexer: "did:web:mirror.test", expiresAt: new Date(expiresAt).toISOString() }]
	});

const knot = knotOf("knot.test");
const secret = { repoDid: "did:plc:secret", knot, private: true };
const held = (repos: Held["repos"], knots: Held["knots"] = {}): Held => ({ knots, repos });

afterEach(() => {
	vi.unstubAllGlobals();
	vi.clearAllMocks();
});

describe("remember", () => {
	it("remembers a private repo and its knot, due right away", () => {
		expect(remember({ knots: {}, repos: {} }, secret)).toEqual({
			knots: { "knot.test": 0 },
			repos: { "did:plc:secret": { knot } }
		});
	});

	it("never remembers a public repo, since every indexer can read it", () => {
		const nothing = { knots: {}, repos: {} };
		expect(remember(nothing, { ...secret, private: false })).toBe(nothing);
	});

	it("keeps what it already knows about a repo", () => {
		const known = held({
			"did:plc:secret": { knot, at: now, expiresAt: now + DAY }
		});
		expect(remember(known, secret)).toBe(known);
	});
});

describe("knowKnots", () => {
	it("takes up the account's knots once each, by host", () => {
		const known = held({}, { "knot.test": now });
		expect(knowKnots(known, ["knot.test", "did:web:other.test", ""]).knots).toEqual({
			"knot.test": now,
			"other.test": 0
		});
		expect(knowKnots(known, ["knot.test"])).toBe(known);
	});

	it("reads a host the way the preference writes it, and skips what isn't one", () => {
		const known = held({});
		expect(knowKnots(known, ["Knot.Test", "https://other.test/", "not a host"]).knots).toEqual({
			"knot.test": 0,
			"other.test": 0
		});
	});
});

describe("privateKnotChanges", () => {
	it("compares hosts as the preference writes them, and skips what isn't one", () => {
		const listed = held({}, { "gone.test": now, "main.test": now });
		expect(
			privateKnotChanges(
				listed,
				{
					ctx: {} as never,
					stored: ["Gone.Test", "main.test", "not a host"],
					keep: ["MAIN.test"]
				},
				now
			)
		).toEqual({ add: [], remove: ["gone.test"] });
	});
});

describe("refreshLeases", () => {
	it("refreshes a due repo on its knot, with a token for the repo", async () => {
		const fetch = knotAnswers(() => leased(now + 3 * DAY));
		const { agent, handle } = agentWith();
		const after = await refreshLeases(agent, held({ "did:plc:secret": { knot } }), now);
		const [url, init] = fetch.mock.calls[0];
		expect(String(url)).toBe(`https://knot.test/xrpc/${REFRESH}`);
		expect(JSON.parse(String(init?.body))).toEqual({ repo: "did:plc:secret" });
		expect(minted(handle)).toEqual([{ aud: "did:plc:secret", lxm: REFRESH }]);
		expect(after.repos["did:plc:secret"]).toEqual({
			knot: "knot.test",
			at: now,
			expiresAt: now + 3 * DAY
		});
	});

	it("leaves a lease alone until half of it has run", async () => {
		const fetch = knotAnswers(() => leased(now + 3 * DAY));
		const { agent } = agentWith();
		const fresh = held({
			"did:plc:secret": { knot, at: now - DAY, expiresAt: now + 2 * DAY }
		});
		expect(await refreshLeases(agent, fresh, now)).toEqual(fresh);
		expect(fetch).not.toHaveBeenCalled();
	});

	it("lists a knot's spaces, taking up repos it didn't know and dropping ones it no longer lists", async () => {
		const fetch = knotAnswers((url) =>
			url.pathname.endsWith(LIST)
				? Response.json({ spaces: [{ uri: "did:plc:secret" }, { uri: "did:plc:found" }] })
				: leased(now + 3 * DAY)
		);
		const { agent, handle } = agentWith();
		const after = await refreshLeases(
			agent,
			held({ "did:plc:gone": { knot } }, { "knot.test": 0 }),
			now
		);
		expect(String(fetch.mock.calls[0][0])).toBe(`https://knot.test/xrpc/${LIST}?limit=100`);
		expect(minted(handle)[0]).toEqual({ aud: "did:web:knot.test", lxm: LIST });
		expect(Object.keys(after.repos).sort()).toEqual(["did:plc:found", "did:plc:secret"]);
		expect(after.knots).toEqual({ "knot.test": now });
	});

	it("doesn't list a knot again within the hour", async () => {
		const fetch = knotAnswers(() => Response.json({ spaces: [] }));
		const { agent, handle } = agentWith();
		const listed = held({}, { "knot.test": now - HOUR / 2 });
		expect(await refreshLeases(agent, listed, now)).toEqual(listed);
		expect(fetch).not.toHaveBeenCalled();
		expect(handle).not.toHaveBeenCalled();
	});

	it("lists it again once the hour is up", async () => {
		const fetch = knotAnswers(() => Response.json({ spaces: [] }));
		const { agent } = agentWith();
		const after = await refreshLeases(agent, held({}, { "knot.test": now - HOUR }), now);
		expect(fetch).toHaveBeenCalledOnce();
		expect(after.knots).toEqual({ "knot.test": now });
	});

	it.each([
		[404, "RepoNotFound"],
		[400, "InvalidRequest"]
	])("forgets a repo the knot answers %i for", async (status, error) => {
		knotAnswers(() => Response.json({ error, message: "no" }, { status }));
		const { agent } = agentWith();
		const after = await refreshLeases(agent, held({ "did:plc:secret": { knot } }), now);
		expect(after.repos).toEqual({});
	});

	it("keeps a repo the knot failed on for now, to try again next time", async () => {
		knotAnswers(() => Response.json({ error: "InternalError" }, { status: 502 }));
		const { agent } = agentWith();
		const due = held({ "did:plc:secret": { knot } }, { "knot.test": 0 });
		expect(await refreshLeases(agent, due, now)).toEqual(due);
	});

	it("waits a day before asking again when no indexer is allowed", async () => {
		knotAnswers(() => Response.json({ leases: [] }));
		const { agent } = agentWith();
		const after = await refreshLeases(agent, held({ "did:plc:secret": { knot } }), now);
		expect(nextDue(after)).toBe(now + DAY);
	});

	it("does nothing for a session signed in before it could refresh", async () => {
		const fetch = knotAnswers(() => leased(now + 3 * DAY));
		const { agent } = agentWith("atproto repo:org.tangled.feed.star");
		const due = held({ "did:plc:secret": { knot } }, { "knot.test": 0 });
		expect(await refreshLeases(agent, due, now)).toEqual(due);
		expect(fetch).not.toHaveBeenCalled();
	});
});

describe("leaseOnce", () => {
	it("asks the repo's knot for a lease as the agent it's given, and nothing else", async () => {
		const fetch = knotAnswers(() => leased(now + 3 * DAY));
		const { agent, handle } = agentWith();

		await leaseOnce(agent, { repoDid: "did:plc:secret", knot: "knot.test" });

		expect(fetch.mock.calls.map(([url]) => String(url))).toEqual([
			`https://knot.test/xrpc/${REFRESH}`
		]);
		expect(minted(handle)).toEqual([{ aud: "did:plc:secret", lxm: REFRESH }]);
	});

	it("never fails the caller, whatever the knot answers", async () => {
		knotAnswers(() => Response.json({ error: "InternalError" }, { status: 502 }));
		const { agent } = agentWith();

		await expect(
			leaseOnce(agent, { repoDid: "did:plc:secret", knot: "knot.test" })
		).resolves.toBeUndefined();
	});

	it("leaves a knot that isn't a host alone", async () => {
		const fetch = knotAnswers(() => leased(now + 3 * DAY));
		const { agent } = agentWith();

		await expect(
			leaseOnce(agent, { repoDid: "did:plc:secret", knot: "not a host" })
		).resolves.toBeUndefined();
		expect(fetch).not.toHaveBeenCalled();
	});
});

describe("keeping leases with the private knots preference", () => {
	const knotsSpaces = (spaces: Record<string, string[]>) =>
		knotAnswers((url) =>
			url.pathname.endsWith(LIST)
				? Response.json({ spaces: (spaces[url.host] ?? []).map((uri) => ({ uri })) })
				: leased(Date.now() + 3 * DAY)
		);

	type Edit = { add: string[]; remove: string[] };
	const nothingSaved = { knots: [], spindles: [], privateKnots: [] };
	const loaded = async (
		read: () => Promise<Preferences> = async () => nothingSaved,
		edit: (changes: Edit) => Promise<string[]> = async () => []
	) => {
		vi.resetModules();
		const edits: Edit[] = [];
		vi.doMock("$app/env", () => ({ browser: true }));
		vi.doMock("#lib/api/preferences.ts", async (importOriginal) => ({
			...(await importOriginal<typeof import("#lib/api/preferences.ts")>()),
			getPreferences: read,
			editPrivateKnots: async (_ctx: unknown, changes: Edit) => {
				edits.push(changes);
				return edit(changes);
			}
		}));
		const storage = new Map<string, string>();
		vi.stubGlobal("localStorage", {
			getItem: (key: string) => storage.get(key) ?? null,
			setItem: (key: string, value: string) => void storage.set(key, value)
		});
		const leases = await import("#lib/api/leases.ts");
		return { leases, edits };
	};
	const sync = (stored: string[], keep: string[] = []) => ({
		ctx: {} as never,
		stored,
		keep
	});

	afterEach(async () => {
		(await import("#lib/api/leases.ts")).stopLeases();
		vi.doUnmock("#lib/api/preferences.ts");
		vi.doUnmock("$app/env");
	});

	it("asks a knot that only the preference lists, with nothing in local storage", async () => {
		const fetch = knotsSpaces({ "knot.test": ["did:plc:secret"] });
		const { leases } = await loaded();
		const { agent } = agentWith();

		await leases.keepLeases(agent, [], sync(["knot.test"]));

		expect(fetch.mock.calls.map(([url]) => new URL(String(url)).pathname)).toEqual([
			`/xrpc/${LIST}`,
			`/xrpc/${REFRESH}`
		]);
	});

	it("saves the knot of a private repo the preference doesn't list yet", async () => {
		knotsSpaces({ "knot.test": ["did:plc:secret"] });
		const { leases, edits } = await loaded();
		const { agent } = agentWith();

		await leases.keepLeases(agent, ["knot.test"], sync([]));

		expect(edits).toEqual([{ add: ["knot.test"], remove: [] }]);
	});

	it("saves the knot of a private repo opened somewhere new", async () => {
		knotsSpaces({ "new.test": ["did:plc:new"] });
		const { leases, edits } = await loaded();
		const { agent } = agentWith();
		await leases.keepLeases(agent, [], sync([]));

		leases.keepLeaseOn(agent, { repoDid: "did:plc:new", knot: "new.test", private: true });

		await vi.waitFor(() => expect(edits).toEqual([{ add: ["new.test"], remove: [] }]));
	});

	it("drops a knot whose listing came back empty", async () => {
		knotsSpaces({});
		const { leases, edits } = await loaded();
		const { agent } = agentWith();

		await leases.keepLeases(agent, [], sync(["gone.test"]));

		expect(edits).toEqual([{ add: [], remove: ["gone.test"] }]);
	});

	it("saves a knot again when a private repo there opens while its removal is in flight", async () => {
		knotsSpaces({});
		let saved = ["gone.test"];
		let answer = () => {};
		const { leases, edits } = await loaded(undefined, async ({ add, remove }) => {
			saved = [...saved.filter((knot) => !remove.includes(knot)), ...add];
			const answered = [...saved];
			if (edits.length === 1) await new Promise<void>((resolve) => (answer = resolve));
			return answered;
		});
		const { agent } = agentWith();
		void leases.keepLeases(agent, [], sync(["gone.test"]));
		await vi.waitFor(() => expect(edits).toEqual([{ add: [], remove: ["gone.test"] }]));

		leases.keepLeaseOn(agent, { repoDid: "did:plc:new", knot: "gone.test", private: true });
		await new Promise((resolve) => setTimeout(resolve, 20));
		answer();

		await vi.waitFor(() => expect(saved).toEqual(["gone.test"]));
	});

	it("keeps the primary and saved knots listed when they come back empty", async () => {
		knotsSpaces({});
		const { leases, edits } = await loaded();
		const { agent } = agentWith();

		await leases.keepLeases(agent, ["main.test"], sync(["main.test"], ["main.test"]));

		expect(edits).toEqual([]);
	});

	it("keeps a knot it couldn't list", async () => {
		knotAnswers(() => Response.json({ error: "Down" }, { status: 502 }));
		const { leases, edits } = await loaded();
		const { agent } = agentWith();

		await leases.keepLeases(agent, [], sync(["flaky.test"]));

		expect(edits).toEqual([]);
	});

	describe("from the signed-in layout", () => {
		const forAlice =
			(stored: Partial<Preferences> = {}) =>
			async () => ({
				...nothingSaved,
				...stored
			});

		it("asks the primary, saved and listed knots, and drops a listed one that came back empty", async () => {
			const fetch = knotsSpaces({});
			const { leases, edits } = await loaded(
				forAlice({ knots: ["saved.test"], privateKnots: ["saved.test", "gone.test"] })
			);
			const { agent } = agentWith();

			leases.keepLeasesFor({} as never, agent, "main.test");

			await vi.waitFor(() =>
				expect(fetch.mock.calls.map(([url]) => new URL(String(url)).host).sort()).toEqual([
					"gone.test",
					"main.test",
					"saved.test"
				])
			);
			await vi.waitFor(() => expect(edits).toEqual([{ add: [], remove: ["gone.test"] }]));
		});

		it("still syncs pocket after the preferences couldn't be read", async () => {
			knotsSpaces({ "main.test": ["did:plc:secret"] });
			const { leases, edits } = await loaded(async () => {
				throw new Error("pocket down");
			});
			const { agent } = agentWith();

			leases.keepLeasesFor({} as never, agent, "main.test");

			await vi.waitFor(() => expect(edits).toEqual([{ add: ["main.test"], remove: [] }]));
		});

		it("does nothing once told to stop before the preferences arrive", async () => {
			const fetch = knotsSpaces({});
			let arrive: (saved: Preferences) => void = () => {};
			const { leases, edits } = await loaded(
				() => new Promise<Preferences>((resolve) => (arrive = resolve))
			);
			const { agent } = agentWith();

			const stop = leases.keepLeasesFor({} as never, agent, "main.test");
			stop();
			arrive(nothingSaved);
			await new Promise((resolve) => setTimeout(resolve, 20));

			expect(fetch).not.toHaveBeenCalled();
			expect(edits).toEqual([]);
		});
	});

	it("never saves one account's knots into another's preference", async () => {
		knotsSpaces({});
		const { leases, edits } = await loaded();
		const { agent } = agentWith();
		await leases.keepLeases(agent, [], sync([]));
		const other = { ...agent, sub: "did:plc:bob" } as unknown as OAuthUserAgent;

		leases.keepLeaseOn(other, { repoDid: "did:plc:new", knot: "new.test", private: true });
		await new Promise((resolve) => setTimeout(resolve, 20));

		expect(edits).toEqual([]);
	});
});

it("asks for both lease calls when signing in", () => {
	expect(metadata.scope.split(" ")).toEqual(
		expect.arrayContaining([`rpc:${REFRESH}?aud=*`, `rpc:${LIST}?aud=*`])
	);
});
