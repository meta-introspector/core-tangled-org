import fc from "fast-check";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { mainSchema as addSecretSchema } from "#lib/api/lexicons/types/org/tangled/secret/addSecret.ts";
import { didOf, type Capability, type KnotOrigin } from "#lib/api/syntax.ts";
import { regressions } from "#lib/testing/pbt.ts";
import type { Fetch } from "#lib/fetch.ts";

const knot = "knot.test" as KnotOrigin;
const minted = vi.hoisted(() => vi.fn());

vi.mock("#lib/auth/agent.ts", () => ({
	createClient: () => ({}),
	mintServiceAuth: async () => "user-token",
	serviceDidForHost: (host: string) => `did:web:${host}`,
	hostForServiceDid: () => null
}));

vi.mock("#lib/api/knot.ts", () => ({
	knotCapabilities: async (asked: KnotOrigin) =>
		asked === "knot.test"
			? (["knot-repo-token-mint"] as unknown as readonly Capability[])
			: null
}));

vi.mock("#lib/api/cob.ts", () => ({
	knotProcedure: minted
}));

const { repoReadFetch, spindleXrpc } = await import("#lib/api/spindlewrite.ts");

const agent = { sub: "did:plc:nel" } as unknown as OAuthUserAgent;
const target = { knot, repoDid: didOf("did:plc:repoproof") };

const stubbed = (body: unknown) => {
	const fetch = vi.fn<Fetch>(async () => new Response(JSON.stringify(body), { status: 200 }));
	vi.stubGlobal("fetch", fetch);
	return fetch;
};

describe("spindle write targets", () => {
	it("mints a repo token under the per-repo session when the knot advertises it", async () => {
		minted.mockResolvedValue({ token: "repo-token" });
		const fetch = stubbed({});
		const client = await spindleXrpc(agent, new URL("https://spindle.test"), target);

		await client.call(addSecretSchema, {
			input: { repo: target.repoDid, key: "K", value: "v" }
		});

		expect(minted).toHaveBeenCalledWith(
			agent,
			knot,
			target.repoDid,
			"org.tangled.repo.mintToken",
			{
				aud: "did:web:spindle.test",
				lxm: "org.tangled.secret.addSecret",
				exp: expect.any(Number)
			},
			{ signal: expect.any(AbortSignal), invalidate: false }
		);
		const sent = new URL(String(fetch.mock.calls[0][0]));
		expect(sent.origin).toBe("https://spindle.test");
		expect(sent.pathname).toBe("/xrpc/org.tangled.secret.addSecret");
		expect(new Headers(fetch.mock.calls[0][1]?.headers).get("authorization")).toBe(
			"Bearer repo-token"
		);
	});

	it("uses user token when the knot lacks the cap or mint will fail", async () => {
		minted.mockClear();
		const olderKnot = stubbed({});
		const incapable = await spindleXrpc(agent, new URL("https://spindle.test"), {
			repoDid: target.repoDid,
			knot: "older-knot.test" as KnotOrigin
		});
		await incapable.call(addSecretSchema, {
			input: { repo: target.repoDid, key: "K", value: "v" }
		});
		expect(minted).not.toHaveBeenCalled();
		expect(new Headers(olderKnot.mock.calls[0][1]?.headers).get("authorization")).toBe(
			"Bearer user-token"
		);

		minted.mockImplementation(() => {
			throw new Error("Exp too far in the future.");
		});
		const failing = stubbed({});
		const client = await spindleXrpc(agent, new URL("https://spindle.test"), target);
		await client.call(addSecretSchema, {
			input: { repo: target.repoDid, key: "K", value: "v" }
		});
		expect(minted).toHaveBeenCalledTimes(1);
		expect(new Headers(failing.mock.calls[0][1]?.headers).get("authorization")).toBe(
			"Bearer user-token"
		);
	});
});

describe("private repo reads", () => {
	const spindle = new URL("https://spindle.test");
	const QUERY =
		"https://spindle.test/xrpc/org.tangled.ci.queryPipelines?repo=did%3Aplc%3Arepoproof";

	afterEach(() => {
		minted.mockReset();
		vi.useRealTimers();
	});

	it("sends a token the repo's knot minted for the method it reads", async () => {
		minted.mockResolvedValue({ token: "read-token" });
		const base = vi.fn<Fetch>(async () => Response.json({ pipelines: [] }));
		await repoReadFetch(agent, target, spindle, base)(QUERY);

		expect(minted).toHaveBeenCalledWith(
			agent,
			knot,
			target.repoDid,
			"org.tangled.repo.mintToken",
			{
				aud: "did:web:spindle.test",
				lxm: "org.tangled.ci.queryPipelines",
				exp: expect.any(Number)
			},
			{ signal: expect.any(AbortSignal), invalidate: false }
		);
		expect(String(base.mock.calls[0][0])).toBe(QUERY);
		expect(new Headers(base.mock.calls[0][1]?.headers).get("authorization")).toBe(
			"Bearer read-token"
		);
	});

	it("reuses a young token while polling and mints a fresh one before it runs out", async () => {
		vi.useFakeTimers();
		minted.mockResolvedValue({ token: "read-token" });
		const base = vi.fn<Fetch>(async () => Response.json({ pipelines: [] }));
		const read = repoReadFetch(
			agent,
			{ ...target, repoDid: didOf("did:plc:polled") },
			spindle,
			base
		);

		await read(QUERY);
		vi.advanceTimersByTime(5_000);
		await read(QUERY);
		expect(minted).toHaveBeenCalledOnce();

		vi.advanceTimersByTime(40_000);
		await read(QUERY);
		expect(minted).toHaveBeenCalledTimes(2);
	});

	it("keeps each read token bound to its caller, repo, audience and method", async () => {
		const reads = fc.record({
			caller: fc.constantFrom("did:plc:one", "did:plc:two"),
			repo: fc.constantFrom("did:plc:first", "did:plc:second"),
			host: fc.constantFrom("spindle.test", "other.test"),
			method: fc.constantFrom("org.tangled.ci.queryPipelines", "org.tangled.ci.getPipeline"),
			wait: fc.constantFrom(0, 1_000, 40_000, 55_000)
		});
		const traces = fc.array(reads, { minLength: 2, maxLength: 24 });
		const history = regressions(
			fileURLToPath(new URL("./spindlewrite.pbt.regressions", import.meta.url))
		);
		vi.useFakeTimers();
		await history.run(
			fc.asyncProperty(traces, async (steps) => {
				vi.advanceTimersByTime(60_000);
				const grants = new Map<
					string,
					{ caller: string; repo: string; aud: string; lxm: string; exp: number }
				>();
				minted.mockImplementation(
					async (who: OAuthUserAgent, _knot, repo, _mint, { aud, lxm, exp }) => {
						const token = `token-${grants.size}`;
						grants.set(`Bearer ${token}`, { caller: who.sub, repo, aud, lxm, exp });
						return { token };
					}
				);
				for (const { caller, repo, host, method, wait } of steps) {
					vi.advanceTimersByTime(wait);
					const spindle = new URL(`https://${host}`);
					const base = vi.fn<Fetch>(async () => Response.json({}));
					const session = { sub: caller } as unknown as OAuthUserAgent;
					const read = repoReadFetch(
						session,
						{ knot, repoDid: didOf(repo) },
						spindle,
						base
					);
					await read(
						new URL(`/xrpc/${method}?repo=${encodeURIComponent(repo)}`, spindle)
					);
					expect(base).toHaveBeenCalledTimes(1);
					const header = new Headers(base.mock.calls[0][1]?.headers).get("authorization");
					const grant = grants.get(header ?? "");
					expect(grant, "the token must name the actual read").toMatchObject({
						caller,
						repo,
						aud: `did:web:${host}`,
						lxm: method
					});
					expect(grant!.exp * 1000, "the token must still be live").toBeGreaterThan(
						Date.now()
					);
				}
			})
		);
	});
});
