import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import type { CommitSummary } from "#lib/api/repo.ts";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";

const commit = (n: number) => ({
	oid: String(n).padStart(40, "0"),
	parents: [],
	tree: "0".repeat(40),
	author: { name: "alice", email: "alice@example.com", when: "2026-01-01T00:00:00Z" },
	committer: { name: "alice", email: "alice@example.com", when: "2026-01-01T00:00:00Z" },
	message: `commit ${n}`,
	extraHeaders: []
});

const makeEvent = (fetchMock: Fetch, search = "") =>
	({
		fetch: fetchMock,
		url: new URL(`https://tangled.test/alice/core/history/main/src/app.css${search}`),
		params: { ref: "main", path: "src/app.css" },
		parent: async () => ({
			publicConfig: { bobbinUrl: "https://bobbin.test" },
			repo: {
				uri: `at://${REPO_DID}/org.tangled.repo.manifest/self`,
				repoDid: REPO_DID,
				git: { defaultBranch: "main", isEmpty: false }
			}
		})
	}) as never;

const logOf = (count: number) =>
	vi.fn<Fetch>().mockImplementation(async (input) => {
		const url = new URL(String(input));
		if (url.pathname !== "/xrpc/org.tangled.temp.git.listCommitsByRef") {
			return Response.json({});
		}
		return Response.json({ commits: Array.from({ length: count }, (_, n) => commit(n + 1)) });
	});

const logRequest = (fetchMock: ReturnType<typeof logOf>) =>
	new URL(
		String(
			fetchMock.mock.calls
				.map(([input]) => input)
				.find((input) => String(input).includes("listCommitsByRef"))
		)
	);

describe("file history load", () => {
	it("asks the mirror for the commits that touched the path", async () => {
		const fetchMock = logOf(2);

		const data = await load(makeEvent(fetchMock, "?page=3"));

		const requested = logRequest(fetchMock);
		expect(requested.searchParams.get("repo")).toBe(REPO_DID);
		expect(requested.searchParams.get("ranges")).toBe("main");
		expect(requested.searchParams.get("path")).toBe("src/app.css");
		expect(requested.searchParams.get("limit")).toBe("51");
		expect(requested.searchParams.get("skip")).toBe("100");
		expect((await data!.commits).map((c: CommitSummary) => c.subject)).toEqual([
			"commit 1",
			"commit 2"
		]);
		expect(await data!.pageCount).toBe(3);
	});

	it("offers a next page only when the mirror had more than a page", async () => {
		const data = await load(makeEvent(logOf(51)));

		expect(await data!.commits).toHaveLength(50);
		expect(await data!.pageCount).toBe(2);
	});

	it("fails the page when the mirror fails instead of showing an empty history", async () => {
		const fetchMock = vi
			.fn<Fetch>()
			.mockResolvedValue(
				Response.json({ error: "Internal", message: "boom" }, { status: 502 })
			);

		const data = await load(makeEvent(fetchMock));

		await expect(data!.commits).rejects.toThrow();
	});
});
