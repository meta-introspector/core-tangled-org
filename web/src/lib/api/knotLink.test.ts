import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { didOf, nsidOf, type Capability, type KnotOrigin } from "#lib/api/syntax.ts";
import { MissingGrant } from "#lib/auth/agent.ts";

const knot = "knot.test" as KnotOrigin;
const repoDid = didOf("did:plc:repoproof");
const advertised = vi.hoisted(() => ({ capabilities: null as readonly string[] | null }));

vi.mock("#lib/api/knot.ts", () => ({
	knotCapabilities: async () => advertised.capabilities as readonly Capability[] | null
}));

const { KnotLacksLinks, mintLink } = await import("#lib/api/knotLink.ts");

const BLOB_CID = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";
const GET_BLOB = nsidOf("com.atproto.sync.getBlob");
const params = { did: repoDid, cid: BLOB_CID };
const URL_OUT = `https://knot.test/xrpc/${GET_BLOB}?did=did%3Aplc%3Arepoproof&cid=${BLOB_CID}&token=link`;

const granted = "atproto rpc:org.tangled.repo.mintLink?aud=*";

const agentWith = (scope = granted) => {
	const handle = vi.fn(async () => Response.json({ token: "service-auth-jwt" }));
	return {
		agent: {
			sub: "did:plc:nel",
			session: { token: { scope } },
			handle
		} as unknown as OAuthUserAgent,
		handle
	};
};

const knotAnswering = (response: Response) => {
	const fetch = vi.fn(async () => response);
	vi.stubGlobal("fetch", fetch);
	return fetch;
};

const minted = (url = URL_OUT) =>
	knotAnswering(Response.json({ url, expiresAt: "2026-11-19T22:41:00.000Z" }));

describe("mintLink", () => {
	afterEach(() => {
		vi.unstubAllGlobals();
		advertised.capabilities = null;
	});

	it("posts the read to mint to the knot under a service token for the repo", async () => {
		advertised.capabilities = ["knot-link"];
		const fetch = minted();
		const { agent, handle } = agentWith();

		const link = await mintLink(agent, knot, repoDid, GET_BLOB, params, "release 1.0.tar.gz");

		expect(link).toEqual({ url: URL_OUT, expiresAt: "2026-11-19T22:41:00.000Z" });
		const [asked] = handle.mock.calls[0] as unknown as [string];
		expect(asked).toContain("aud=did%3Aplc%3Arepoproof");
		expect(asked).toContain("lxm=org.tangled.repo.mintLink");
		const [url, init] = fetch.mock.calls[0] as unknown as [URL | string, RequestInit];
		expect(String(url)).toBe("https://knot.test/xrpc/org.tangled.repo.mintLink");
		expect(init.method).toBe("POST");
		expect(new Headers(init.headers).get("authorization")).toBe("Bearer service-auth-jwt");
		expect(JSON.parse(String(init.body))).toEqual({
			repo: "did:plc:repoproof",
			method: GET_BLOB,
			params,
			download: "release 1.0.tar.gz"
		});
	});

	it("leaves the download out when there isn't one", async () => {
		advertised.capabilities = ["knot-link"];
		const fetch = minted();

		await mintLink(agentWith().agent, knot, repoDid, GET_BLOB, params);

		const [, init] = fetch.mock.calls[0] as unknown as [URL, RequestInit];
		expect(JSON.parse(String(init.body))).not.toHaveProperty("download");
	});

	it("names the missing grant for a session signed in before mintLink was asked for, without calling anyone", async () => {
		advertised.capabilities = ["knot-link"];
		const fetch = minted();
		const { agent, handle } = agentWith("atproto rpc:com.atproto.repo.createRecord?aud=*");

		await expect(mintLink(agent, knot, repoDid, GET_BLOB, params)).rejects.toBeInstanceOf(
			MissingGrant
		);
		expect(handle).not.toHaveBeenCalled();
		expect(fetch).not.toHaveBeenCalled();
	});

	it("says so, and mints nothing, when the knot doesn't advertise links", async () => {
		advertised.capabilities = ["knot-repo-token-mint"];
		const fetch = minted();
		const { agent, handle } = agentWith();

		await expect(mintLink(agent, knot, repoDid, GET_BLOB, params)).rejects.toBeInstanceOf(
			KnotLacksLinks
		);
		expect(handle).not.toHaveBeenCalled();
		expect(fetch).not.toHaveBeenCalled();
	});

	it("tries the mint when the knot couldn't be asked what it supports", async () => {
		advertised.capabilities = null;
		const fetch = minted();

		await mintLink(agentWith().agent, knot, repoDid, GET_BLOB, params);

		expect(fetch).toHaveBeenCalledOnce();
	});

	it("fails when the knot refuses the mint", async () => {
		advertised.capabilities = ["knot-link"];
		knotAnswering(Response.json({ error: "RepoNotFound" }, { status: 400 }));

		await expect(
			mintLink(agentWith().agent, knot, repoDid, GET_BLOB, params)
		).rejects.toThrow();
	});

	it.each([
		["a script url", "javascript:alert(1)"],
		["plain http", "http://knot.test/xrpc/x?token=link"],
		["another host", "https://elsewhere.test/xrpc/x?token=link"],
		["a host that only starts like the knot", "https://knot.test.evil.test/xrpc/x"],
		["something that isn't a url", "not a url"]
	])("won't hand back %s as the link", async (_, url) => {
		advertised.capabilities = ["knot-link"];
		minted(url);

		await expect(
			mintLink(agentWith().agent, knot, repoDid, GET_BLOB, params)
		).rejects.toThrow();
	});
});
