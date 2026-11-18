import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { knowKnots, nextDue, refreshLeases, remember, type Held } from "#lib/api/leases.ts";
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

it("asks for both lease calls when signing in", () => {
	expect(metadata.scope.split(" ")).toEqual(
		expect.arrayContaining([`rpc:${REFRESH}?aud=*`, `rpc:${LIST}?aud=*`])
	);
});
