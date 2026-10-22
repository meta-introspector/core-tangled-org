import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { describe, expect, it, vi } from "vitest";
import { createBobbinClient } from "#lib/api/client.ts";
import type { Auth } from "#lib/auth.svelte.ts";
import { loadFeed, loadFollowingFeed } from "#lib/components/timeline/load.ts";

vi.mock("#lib/auth/agent.ts", () => ({
	mintServiceAuth: vi.fn(async () => "the-jwt"),
	serviceDidForHost: () => "did:web:bobbin.test"
}));

const answering = (status: number, body: unknown) =>
	vi.fn(async (_input: RequestInfo | URL, _init?: RequestInit) =>
		Response.json(body, { status })
	);

describe("loadFeed", () => {
	it("says so when bobbin wants a viewer, instead of showing nobody you follow", async () => {
		const fetch = answering(401, {
			error: "AuthRequired",
			message: "followingOnly requires a viewer"
		});
		const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch });

		await expect(loadFeed({ ctx, followingOnly: true })).rejects.toThrow();
	});

	it("still shows an empty feed when bobbin is down", async () => {
		const fetch = answering(500, { error: "InternalServerError" });
		const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch });

		expect(await loadFeed({ ctx, followingOnly: false })).toEqual([]);
	});
});

describe("loadFollowingFeed", () => {
	const auth = (did: string | null) =>
		({ currentDid: did, agent: { sub: did } as unknown as OAuthUserAgent }) as unknown as Auth;

	it("asks for the following feed as the signed viewer", async () => {
		const fetch = answering(200, { feed: [] });
		vi.stubGlobal("fetch", fetch);
		try {
			expect(await loadFollowingFeed(auth("did:plc:alice"), "https://bobbin.test")).toEqual(
				[]
			);
		} finally {
			vi.unstubAllGlobals();
		}

		const [url, init] = fetch.mock.calls[0];
		expect(String(url)).toContain("org.tangled.feed.getTimeline");
		expect(String(url)).toContain("followingOnly=true");
		expect(new Headers(init?.headers).get("authorization")).toBe("Bearer the-jwt");
	});

	it("has nothing to ask for when nobody is signed in", async () => {
		const fetch = answering(200, { feed: [] });
		vi.stubGlobal("fetch", fetch);
		try {
			expect(await loadFollowingFeed(auth(null), "https://bobbin.test")).toEqual([]);
		} finally {
			vi.unstubAllGlobals();
		}
		expect(fetch).not.toHaveBeenCalled();
	});
});
