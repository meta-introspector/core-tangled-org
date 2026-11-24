import { describe, expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";
import { load } from "./+layout.ts";

vi.mock("$app/env", () => ({ browser: true }));

describe("repo tab navigation", () => {
	it("uses server counts on hydration and refreshes once on a tab switch", async () => {
		const counts = { stars: 5, issues: 4, pulls: 3, forks: 2 };
		const refreshed = { ...counts, issues: 9 };
		const fetch = vi.fn<Fetch>(async () =>
			Response.json({
				public: true,
				complete: false,
				counts: refreshed
			})
		);
		const data = {
			repo: Promise.resolve({ ownerDid: "did:plc:owner", name: "proposal" }),
			counts
		};
		const event = (path: string, serverData = data) =>
			({
				url: new URL(`https://web.test/owner.test/proposal${path}`),
				fetch,
				data: serverData,
				parent: async () => ({ publicConfig: { bobbinUrl: "https://bobbin.test" } })
			}) as unknown as Parameters<typeof load>[0];

		expect(await load(event(""))).toBe(data);
		expect(fetch).not.toHaveBeenCalled();

		const tab = await load(event("/issues"));
		expect(await tab?.counts).toEqual(refreshed);
		expect(fetch).toHaveBeenCalledTimes(1);
		const url = new URL(String(fetch.mock.calls[0][0]));
		expect(url.pathname).toBe("/xrpc/org.tangled.temp.repo.getRepoView");
		expect(Object.fromEntries(url.searchParams)).toEqual({
			owner: "did:plc:owner",
			name: "proposal"
		});

		const freshData = { ...data, counts: refreshed };
		expect(await load(event("/issues", freshData))).toBe(freshData);
		expect(fetch).toHaveBeenCalledTimes(1);
	});
});
