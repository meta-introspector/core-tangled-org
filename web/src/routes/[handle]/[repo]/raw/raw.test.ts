import fc from "fast-check";
import { regressions } from "#lib/testing/pbt.ts";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { GET } from "#routes/[handle]/[repo]/raw/[ref]/[...path]/+server.ts";

const REPO_DID = "did:plc:limpet";

const repo = vi.hoisted(() => ({ resolveRepoFromParams: vi.fn() }));
vi.mock("#lib/server/repo.ts", () => repo);

const resolved = (
	visibility?: "private" | "public",
	serviceUrl = "https://bobbin.test",
	repo = REPO_DID
) => ({
	git: { ctx: { serviceUrl }, repo },
	view: { value: { visibility } }
});

const call = async (query = "", ref = "main", path = "dir/a.png") => {
	const url = new URL("https://tangled.test/boltless.dev/squid/raw");
	url.search = query;
	const event = {
		url,
		params: { handle: "boltless.dev", repo: "squid", ref, path }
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

const filename = fc
	.array(fc.constantFrom("readme", "é", "#", "?", "&", "%20", " "), {
		minLength: 1,
		maxLength: 8
	})
	.map((parts) => parts.join("") + ".txt");

it("never makes a private raw redirect cacheable or forwards caller credentials", async () => {
	await regressions("proptest-regressions/raw-links.jsonl").run(
		fc.asyncProperty(fc.nat(), filename, fc.boolean(), async (id, file, download) => {
			const did = `did:plc:repo${id}`;
			const mirror = `https://mirror-${id}.test`;
			const ref = `feature/${id}`;
			const path = `docs/${file}`;
			const query = `?token=caller-token&repo=foreign-repo${download ? "&download" : ""}`;
			for (const visibility of ["private", "public", undefined] as const) {
				repo.resolveRepoFromParams.mockResolvedValue(resolved(visibility, mirror, did));
				const res = await call(query, ref, path);
				expect(res.status).toBe(302);
				expect(res.headers.get("cache-control"), `${visibility} redirect`).toBe(
					visibility === "private" ? "private, no-store" : "public, no-cache"
				);
				const location = new URL(res.headers.get("location")!);
				expect(location.origin).toBe(mirror);
				expect(location.pathname).toBe("/xrpc/org.tangled.temp.git.getBlob");
				expect(Object.fromEntries(location.searchParams)).toEqual({
					repo: did,
					ref,
					path,
					...(download ? { download: "true" } : {})
				});
			}
		})
	);
});
