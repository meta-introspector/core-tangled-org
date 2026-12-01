import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";

const jsonResponse = (body: unknown, status = 200): Response =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const branch = (name: string, when = "2026-01-01T00:00:00Z") => {
	const signature = { name: "Alice", email: "alice@example.com", when };
	return { name, oid: "0c4d0e9ba1f0", message: "", author: signature, committer: signature };
};

const makeEvent = ({ canAdminister = true }: { canAdminister?: boolean } = {}) => {
	const fetchMock = vi.fn<Fetch>();
	return {
		fetchMock,
		event: {
			url: new URL("http://web.test/alice/site/settings/sites"),
			fetch: fetchMock,
			parent: async () => ({
				access: { role: "owner", canPush: true, canAdminister },
				publicConfig: {
					bobbinUrl: "https://bobbin.test",
					knotMirrorUrl: "https://knot.test"
				},
				repo: {
					uri: `at://${REPO_DID}/org.tangled.repo.manifest/self`,
					repoDid: REPO_DID,
					ownerHandle: "alice",
					name: "site",
					private: false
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

describe("sites settings load", () => {
	it("offers the repo's real branches, the default first", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			jsonResponse({
				defaultBranch: "main",
				branches: [
					branch("docs", "2026-01-05T00:00:00Z"),
					branch("main"),
					branch("preview", "2026-01-03T00:00:00Z")
				]
			})
		);

		const data = await runLoad(event);
		expect(await data.branches).toEqual(["main", "docs", "preview"]);

		const requested = new URL(fetchMock.mock.calls[0][0] as URL);
		expect(requested.pathname).toBe("/xrpc/org.tangled.temp.git.listBranches");
		expect(requested.searchParams.get("repo")).toBe(REPO_DID);
	});

	it("reads a knot that lists no branches as no choices", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(jsonResponse({ branches: [] }));
		expect(await (await runLoad(event)).branches).toEqual([]);
	});

	it("keeps the panel loadable when the branch list cannot be read", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockRejectedValue(new Error("knot down"));
		expect(await (await runLoad(event)).branches).toEqual([]);
	});

	it("still turns a non-owner away before reading anything", async () => {
		const { event, fetchMock } = makeEvent({ canAdminister: false });
		await expect(load(event)).rejects.toMatchObject({ status: 403 });
		expect(fetchMock).not.toHaveBeenCalled();
	});
});
