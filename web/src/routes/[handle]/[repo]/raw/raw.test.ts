import { beforeEach, describe, expect, it, vi } from "vitest";
import { GET } from "#routes/[handle]/[repo]/raw/[ref]/[...path]/+server.ts";

const REPO_DID = "did:plc:limpet";

const repo = vi.hoisted(() => ({ resolveRepoFromParams: vi.fn() }));
vi.mock("#lib/server/repo.ts", () => repo);

const call = async (query = "") => {
	const url = new URL(`https://tangled.test/boltless.dev/squid/raw/main/dir/a.png${query}`);
	const event = {
		url,
		params: { handle: "boltless.dev", repo: "squid", ref: "main", path: "dir/a.png" }
	} as unknown as Parameters<typeof GET>[0];
	const res = await GET(event);
	return new URL(res.headers.get("location") ?? "");
};

beforeEach(() => {
	repo.resolveRepoFromParams.mockReset().mockResolvedValue({
		git: { ctx: { serviceUrl: "https://bobbin.test" }, repo: REPO_DID }
	});
});

describe("GET /[handle]/[repo]/raw/[ref]/[...path]", () => {
	it("redirects a view to the blob without asking for a download", async () => {
		const location = await call();
		expect(location.pathname).toBe("/xrpc/org.tangled.temp.git.getBlob");
		expect(location.searchParams.has("download")).toBe(false);
	});

	it("passes a download request on so the mirror names the file", async () => {
		const location = await call("?download");
		expect(location.searchParams.get("download")).toBe("true");
		expect(location.searchParams.get("path")).toBe("dir/a.png");
	});
});
