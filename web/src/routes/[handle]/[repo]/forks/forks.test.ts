import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";

const fork = (owner: string, name: string) => ({
	uri: `at://did:plc:${name}/org.tangled.repo.manifest/self`,
	value: { declaration: { owner, name }, createdAt: "2026-08-01T00:00:00Z" }
});

// the load event boiled down to what the loader actually reads
const makeEvent = ({
	search = "",
	repoDid = REPO_DID
}: { search?: string; repoDid?: string | null } = {}) => {
	const fetchMock = vi.fn<Fetch>();
	return {
		fetchMock,
		event: {
			url: new URL(`http://web.test/tangled.org/core/forks${search}`),
			params: { handle: "tangled.org", repo: "core" },
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: { repoDid: repoDid ?? undefined, ownerHandle: "tangled.org", name: "core" }
			})
		} as never
	};
};

// PageLoad's return type allows void, but this loader always answers
const runLoad = async (event: never) => {
	const data = await load(event);
	expect(data).toBeDefined();
	return data!;
};

const requestParams = (fetchMock: ReturnType<typeof vi.fn>) => {
	const init = fetchMock.mock.calls[0][1] as RequestInit;
	return (JSON.parse(String(init.body)) as { params: Record<string, unknown> }).params;
};

describe("forks load", () => {
	it("lists the first page of forks and counts pages from the total", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			Response.json({
				output: { items: [fork("did:plc:bob", "reef")], total: 120 },
				data: {}
			})
		);

		const data = await runLoad(event);

		expect(data.page).toBe(1);
		expect(await data.pageCount).toBe(3);
		expect(await data.forks).toMatchObject([{ name: "reef", repoDid: "did:plc:reef" }]);
		expect(requestParams(fetchMock)).toEqual({ subject: REPO_DID, limit: 50 });
	});

	it("asks for the page in the url", async () => {
		const { event, fetchMock } = makeEvent({ search: "?page=3" });
		fetchMock.mockResolvedValue(Response.json({ output: { items: [], total: 120 }, data: {} }));

		const data = await runLoad(event);

		expect(data.page).toBe(3);
		await data.forks;
		expect(requestParams(fetchMock)).toEqual({ subject: REPO_DID, limit: 50, offset: 100 });
	});

	it("is empty without a repo did or when bobbin fails", async () => {
		const noDid = makeEvent({ repoDid: null });
		const noDidData = await runLoad(noDid.event);
		expect(await noDidData.forks).toEqual([]);
		expect(await noDidData.pageCount).toBe(1);
		expect(noDid.fetchMock).not.toHaveBeenCalled();

		const failing = makeEvent();
		failing.fetchMock.mockResolvedValue(new Response("boom", { status: 502 }));
		const failingData = await runLoad(failing.event);
		expect(await failingData.forks).toEqual([]);
		expect(await failingData.pageCount).toBe(1);
	});
});
