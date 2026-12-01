import { describe, expect, it, vi } from "vitest";
import { GET } from "./+server";

const REPO_DID = "did:plc:repoproof";
const BLOB_CID = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";

const { repo, listArtifacts } = vi.hoisted(() => ({
	repo: { visibility: undefined as "private" | undefined },
	listArtifacts: vi.fn()
}));

vi.mock("#lib/server/repo.ts", () => ({
	resolveRepoFromParams: async () => ({
		ctx: {},
		git: { repo: REPO_DID },
		view: { knot: "knot.example.com", value: repo }
	})
}));

vi.mock("#lib/api/artifact.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/artifact.ts")>()),
	listArtifacts: listArtifacts.mockImplementation(async () => [
		{
			uri: `at://${REPO_DID}/org.tangled.repo.artifact/3kabc`,
			name: "release.tar.gz",
			blobCid: BLOB_CID
		}
	])
}));

const download = async (fetch: () => Promise<Response>) =>
	GET({
		params: { handle: "alice", repo: "secret", rkey: "3kabc" },
		request: new Request("https://tangled.org/alice/secret/artifacts/3kabc"),
		fetch
	} as unknown as Parameters<typeof GET>[0]);

const statusOf = (upstream: Response) =>
	download(async () => upstream).then(
		(response) => response.status,
		(thrown: { status: number }) => thrown.status
	);

describe("GET /[handle]/[repo]/artifacts/[rkey]", () => {
	it("streams the blob the knot hands over", async () => {
		const response = await download(
			async () => new Response("bytes", { headers: { "content-length": "5" } })
		);
		expect(await response.text()).toBe("bytes");
		expect(response.headers.get("content-disposition")).toContain("release.tar.gz");
	});

	it("doesn't resolve or fetch a private artifact through the anonymous fallback", async () => {
		repo.visibility = "private";
		listArtifacts.mockClear();
		const fetch = vi.fn(async () => new Response("private artifact bytes"));
		try {
			await expect(download(fetch)).rejects.toMatchObject({ status: 404 });
			expect(listArtifacts).not.toHaveBeenCalled();
			expect(fetch).not.toHaveBeenCalled();
		} finally {
			repo.visibility = undefined;
		}
	});

	it("answers 404 when the blob is missing or hidden, and 502 for any other refusal", async () => {
		await expect(statusOf(new Response("", { status: 404 }))).resolves.toBe(404);
		await expect(
			statusOf(Response.json({ error: "RepoNotFound" }, { status: 400 }))
		).resolves.toBe(404);
		await expect(
			statusOf(Response.json({ error: "InvalidRequest" }, { status: 400 }))
		).resolves.toBe(502);
		await expect(statusOf(new Response("", { status: 500 }))).resolves.toBe(502);
	});
});
