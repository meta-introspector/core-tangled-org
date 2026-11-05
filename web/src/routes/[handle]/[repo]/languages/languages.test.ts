import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";

const makeEvent = (languages?: { name: string; size: number }[]) => {
	const fetchMock = vi.fn<Fetch>();
	return {
		fetchMock,
		event: {
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: {
					uri: `at://${REPO_DID}/org.tangled.repo.manifest/self`,
					repoDid: REPO_DID,
					git: { defaultBranch: "main", isEmpty: false, languages }
				}
			})
		} as never
	};
};

const runLoad = async (event: never) => {
	const data = await load(event);
	expect(data).toBeDefined();
	return data!;
};

describe("languages load", () => {
	it("shows the languages bobbin has for the default branch without asking the mirror", async () => {
		const { event, fetchMock } = makeEvent([
			{ name: "Rust", size: 30 },
			{ name: "Go", size: 10 }
		]);

		const data = await runLoad(event);

		expect(await data.languages).toMatchObject([
			{ name: "Rust", percentage: 75 },
			{ name: "Go", percentage: 25 }
		]);
		expect(fetchMock).not.toHaveBeenCalled();
	});

	it("shows no languages when bobbin found none", async () => {
		const { event, fetchMock } = makeEvent([]);

		expect(await (await runLoad(event)).languages).toEqual([]);
		expect(fetchMock).not.toHaveBeenCalled();
	});

	it("asks the mirror for the default branch when bobbin has no languages yet", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			Response.json({ ref: "main", languages: [{ name: "TypeScript", size: 10 }] })
		);

		const data = await runLoad(event);

		expect(await data.languages).toMatchObject([{ name: "TypeScript", percentage: 100 }]);
		const requested = new URL(String(fetchMock.mock.calls[0][0]));
		expect(requested.pathname).toBe("/xrpc/sh.tangled.git.temp.listLanguages");
		expect(requested.searchParams.get("repo")).toBe(REPO_DID);
		expect(requested.searchParams.get("ref")).toBe("main");
	});
});
