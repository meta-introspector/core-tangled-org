import { describe, expect, it, vi } from "vitest";
import { GET } from "./+server";

const REPO_DID = "did:plc:repoproof";
const BLOB_CID = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";

vi.mock("#lib/server/repo.ts", () => ({
	resolveRepoFromParams: async () => ({
		ctx: {},
		git: { repo: REPO_DID },
		view: { knot: "knot.example.com" }
	})
}));

vi.mock("#lib/api/artifact.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/artifact.ts")>()),
	listArtifacts: async () => [
		{
			uri: `at://${REPO_DID}/org.tangled.repo.artifact/3kabc`,
			name: "release.tar.gz",
			blobCid: BLOB_CID
		}
	]
}));

const download = (upstream: Response) =>
	GET({
		params: { handle: "alice", repo: "secret", rkey: "3kabc" },
		request: new Request("https://tangled.org/alice/secret/artifacts/3kabc"),
		fetch: async () => upstream
	} as unknown as Parameters<typeof GET>[0]);

const statusOf = (upstream: Response) =>
	download(upstream).then(
		(response) => response.status,
		(thrown: { status: number }) => thrown.status
	);

describe("GET /[handle]/[repo]/artifacts/[rkey]", () => {
	it("streams the blob the knot hands over", async () => {
		const response = await download(
			new Response("bytes", { headers: { "content-length": "5" } })
		);
		expect(await response.text()).toBe("bytes");
		expect(response.headers.get("content-disposition")).toContain("release.tar.gz");
	});

	it("answers 404 when the knot says the blob is missing", async () => {
		await expect(statusOf(new Response("", { status: 404 }))).resolves.toBe(404);
	});

	it("answers 404 when the knot won't show the repo without a token, as a private repo's member sees it", async () => {
		const refused = Response.json({ error: "RepoNotFound" }, { status: 400 });
		await expect(statusOf(refused)).resolves.toBe(404);
	});

	it("answers 502 for any other refusal", async () => {
		await expect(
			statusOf(Response.json({ error: "InvalidRequest" }, { status: 400 }))
		).resolves.toBe(502);
		await expect(statusOf(new Response("", { status: 500 }))).resolves.toBe(502);
	});
});
