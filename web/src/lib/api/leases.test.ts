import fc from "fast-check";
import { fileURLToPath } from "node:url";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Preferences } from "#lib/api/preferences.ts";
import {
	knowKnots,
	leaseOnce,
	privateKnotChanges,
	refreshLeases,
	remember,
	type Held
} from "#lib/api/leases.ts";
import { knotOf } from "#lib/api/syntax.ts";
import metadata from "#lib/oauth-client-metadata.ts";
import { knobs, regressions } from "#lib/testing/pbt.ts";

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
	it("never remembers a public repo, since every indexer can read it", () => {
		const nothing = { knots: {}, repos: {} };
		expect(remember(nothing, { ...secret, private: false })).toBe(nothing);
	});
});

describe("knowKnots", () => {
	it("normalizes and deduplicates hosts as preferences write them, skipping invalid entries", () => {
		const known = held({}, { "knot.test": now });
		expect(
			knowKnots(known, [
				"Knot.Test",
				"did:web:other.test",
				"https://third.test/",
				"",
				"not a host"
			]).knots
		).toEqual({
			"knot.test": now,
			"other.test": 0,
			"third.test": 0
		});
		expect(knowKnots(known, ["knot.test"])).toBe(known);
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

	it("follows a repo to the knot it moved to when its old knot is gone", async () => {
		knotAnswers((url) => {
			if (url.host === "old.test") throw new TypeError("fetch failed");
			return leased(now + 3 * DAY);
		});
		const { agent } = agentWith();
		const before = held({ "did:plc:secret": { knot: knotOf("old.test") } });
		const after = await refreshLeases(agent, remember(before, secret), now);
		expect(after.repos["did:plc:secret"]).toEqual({
			knot: "knot.test",
			at: now,
			expiresAt: now + 3 * DAY
		});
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
		return { leases, edits, storage };
	};
	const sync = (stored: string[], keep: string[] = []) => ({
		ctx: {} as never,
		stored,
		keep
	});

	afterEach(async () => {
		(await import("#lib/api/leases.ts")).stopLeases();
		vi.useRealTimers();
		vi.doUnmock("#lib/api/preferences.ts");
		vi.doUnmock("$app/env");
	});

	describe("from the keeper timer", () => {
		const start = async (ttl = DAY, keeper?: Awaited<ReturnType<typeof loaded>>) => {
			vi.useFakeTimers();
			vi.setSystemTime(now);
			const state = { exists: false, blocked: false, down: false };
			const attempts: number[] = [];
			let expiry = 0;
			const fetch = knotAnswers((url, init) => {
				if (url.pathname.endsWith(LIST))
					return Response.json({ spaces: state.exists ? [{ uri: secret.repoDid }] : [] });
				expect(url.pathname).toBe(`/xrpc/${REFRESH}`);
				expect(JSON.parse(String(init?.body))).toEqual({ repo: secret.repoDid });
				attempts.push(Date.now());
				if (state.down) return Response.json({ error: "Down" }, { status: 503 });
				if (!state.exists) return Response.json({ error: "RepoNotFound" }, { status: 404 });
				if (state.blocked) return Response.json({ leases: [] });
				expiry = Date.now() + ttl;
				return leased(expiry);
			});
			const { leases, storage } = keeper ?? (await loaded());
			storage.clear();
			const { agent } = agentWith();
			await leases.keepLeases(agent, [knot]);
			return {
				leases,
				fetch,
				state,
				attempts,
				live: () => !state.blocked && Date.now() < expiry,
				block: () => {
					state.blocked = true;
					expiry = 0;
				}
			};
		};

		const advance = (ms: number) => vi.advanceTimersByTimeAsync(ms);

		const discover = async (fixture: Awaited<ReturnType<typeof start>>) => {
			fixture.state.exists = true;
			await advance(DAY);
			expect(fixture.attempts, "first lease after discovery").toEqual([now + DAY]);
			expect(fixture.live()).toBe(true);
		};

		it("discovers a repo on a previously empty knot on the next daily pass", async () => {
			const fixture = await start();
			const paths = () =>
				fixture.fetch.mock.calls.map(([input]) => new URL(new Request(input).url).pathname);
			expect(paths()).toEqual([`/xrpc/${LIST}`]);
			await advance(HOUR);
			fixture.state.exists = true;
			await advance(DAY - HOUR - 1);
			expect(fixture.fetch).toHaveBeenCalledTimes(1);
			expect(fixture.live()).toBe(false);
			await advance(1);
			expect(paths()).toEqual([`/xrpc/${LIST}`, `/xrpc/${LIST}`, `/xrpc/${REFRESH}`]);
			expect(fixture.live()).toBe(true);
		});

		it("backs off when blocked and regrants on the next due pass after unblock", async () => {
			const fixture = await start();
			await discover(fixture);
			fixture.block();
			expect(fixture.live()).toBe(false);
			await advance(DAY / 2);
			const blockedAt = now + DAY + DAY / 2;
			expect(fixture.attempts, "blocked refresh").toEqual([now + DAY, blockedAt]);
			expect(fixture.live()).toBe(false);
			fixture.state.blocked = false;
			await advance(DAY - 1);
			expect(fixture.attempts, "no early retry after unblock").toHaveLength(2);
			expect(fixture.live()).toBe(false);
			await advance(1);
			expect(fixture.attempts, "retry after an empty lease response").toEqual([
				now + DAY,
				blockedAt,
				blockedAt + DAY
			]);
			expect(fixture.live()).toBe(true);
		});

		const renewAndRecover = async (
			halfHours: number,
			keeper: Awaited<ReturnType<typeof loaded>>
		) => {
			const half = halfHours * HOUR;
			const fixture = await start(2 * half, keeper);
			try {
				await discover(fixture);
				await advance(half - 1);
				expect(fixture.attempts, "no refresh before half-life").toHaveLength(1);
				await advance(1);
				const renewedAt = now + DAY + half;
				expect(fixture.attempts, "normal renewal before expiry").toEqual([
					now + DAY,
					renewedAt
				]);
				fixture.state.down = true;
				const expiresAt = renewedAt + 2 * half;
				await advance(2 * half - 1);
				expect(fixture.live(), "renewal extended the lease through its old expiry").toBe(
					true
				);
				await advance(1);
				expect(fixture.attempts.at(-1), "failed renewal at expiry").toBe(expiresAt);
				expect(fixture.live(), "lease expired during failed renewals").toBe(false);
				fixture.state.down = false;
				await advance(HOUR - 1);
				expect(fixture.live(), "still expired before the next retry").toBe(false);
				await advance(1);
				expect(fixture.attempts.at(-1), "retry after expiry").toBe(expiresAt + HOUR);
				expect(fixture.live()).toBe(true);
			} finally {
				fixture.leases.stopLeases();
			}
		};

		it(
			"renews before expiry and recovers after failed renewals outlast the lease",
			{ timeout: 5_000 + knobs().numRuns * 150 },
			async () => {
				const keeper = await loaded();
				await regressions(
					fileURLToPath(new URL("leases.timer.regressions", import.meta.url))
				).run(
					fc.asyncProperty(fc.integer({ min: 12, max: 18 }), (halfHours) =>
						renewAndRecover(halfHours, keeper)
					)
				);
			}
		);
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

	it("keeps renewing the signed-in account's leases after leasing a repo as another account", async () => {
		vi.useFakeTimers();
		vi.setSystemTime(now);
		const refreshed: string[] = [];
		knotAnswers((url, init) => {
			const org = new Headers(init?.headers).get("authorization") === "Bearer org-jwt";
			if (url.pathname.endsWith(LIST))
				return Response.json({
					spaces: [{ uri: org ? "did:plc:orgrepo" : secret.repoDid }]
				});
			const { repo } = JSON.parse(String(init?.body)) as { repo: string };
			refreshed.push(`${org ? "org" : "alice"} ${repo}`);
			return leased(Date.now() + DAY);
		});
		const { leases } = await loaded();
		const { agent } = agentWith();
		await leases.keepLeases(agent, [knot]);
		const org = {
			...agent,
			sub: "did:plc:org",
			handle: vi.fn(async () => Response.json({ token: "org-jwt" }))
		} as unknown as OAuthUserAgent;

		leases.keepLeaseOn(org, { repoDid: "did:plc:orgrepo", knot, private: true });
		await vi.advanceTimersByTimeAsync(DAY / 2);

		expect(refreshed.filter((entry) => entry === `alice ${secret.repoDid}`)).toHaveLength(2);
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
