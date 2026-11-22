import { beforeEach, describe, expect, it, vi } from "vitest";
import { GET } from "#routes/[handle]/[repo]/raw/[ref]/[...path]/+server.ts";

const REPO_DID = "did:plc:limpet";

const repo = vi.hoisted(() => ({ resolveRepoFromParams: vi.fn() }));
vi.mock("#lib/server/repo.ts", () => repo);

const resolved = (visibility?: "private") => ({
	git: { ctx: { serviceUrl: "https://bobbin.test" }, repo: REPO_DID },
	view: { value: { visibility } }
});

const call = async (query = "") => {
	const url = new URL(`https://tangled.test/boltless.dev/squid/raw/main/dir/a.png${query}`);
	const event = {
		url,
		params: { handle: "boltless.dev", repo: "squid", ref: "main", path: "dir/a.png" }
	} as unknown as Parameters<typeof GET>[0];
	return GET(event);
};

beforeEach(() => {
	repo.resolveRepoFromParams.mockReset().mockResolvedValue(resolved());
});

describe("GET /[handle]/[repo]/raw/[ref]/[...path]", () => {
	it("doesn't cache a private redirect even without a viewer hook", async () => {
		repo.resolveRepoFromParams.mockResolvedValue(resolved("private"));
		const response = await call();
		expect(response.status).toBe(302);
		expect(response.headers.get("cache-control")).toBe("private, no-store");
	});

	it("redirects a view to the blob without asking for a download", async () => {
		const res = await call();
		expect(res.status).toBe(302);
		expect(res.headers.get("cache-control")).toBe("public, no-cache");
		const location = new URL(res.headers.get("location") ?? "");
		expect(location.pathname).toBe("/xrpc/org.tangled.temp.git.getBlob");
		expect(location.searchParams.has("download")).toBe(false);
	});

	it("passes a download request on so the mirror names the file", async () => {
		const res = await call("?download");
		const location = new URL(res.headers.get("location") ?? "");
		expect(location.searchParams.get("download")).toBe("true");
		expect(location.searchParams.get("path")).toBe("dir/a.png");
	});
});
