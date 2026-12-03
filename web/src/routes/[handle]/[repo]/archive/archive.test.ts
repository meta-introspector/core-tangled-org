import { isHttpError } from "@sveltejs/kit";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ClientResponseError } from "#lib/api/client.ts";
import { GET } from "#routes/[handle]/[repo]/archive/[...ref]/+server.ts";

const COMMIT = "6f1d3a2b4c5d6e7f8091a2b3c4d5e6f708192a3b";
const REPO_DID = "did:plc:limpet";

vi.mock("#lib/server/config.ts", () => ({
	getConfig: () => ({ bobbinUrl: "https://bobbin.test" })
}));
const repo = vi.hoisted(() => ({ resolveRepoFromParams: vi.fn() }));
vi.mock("#lib/server/repo.ts", () => repo);
const mirror = vi.hoisted(() => ({ commitAtRef: vi.fn() }));
vi.mock("#lib/api/knotmirror.ts", () => mirror);

const call = async (path: string, userAgent = "curl/8") => {
	const url = new URL(`https://tangled.test/boltless.dev/squid/archive/${path}`);
	const event = {
		url,
		params: {
			handle: "boltless.dev",
			repo: "squid",
			ref: decodeURIComponent(url.pathname.replace("/boltless.dev/squid/archive/", ""))
		},
		request: new Request(url, { headers: { "user-agent": userAgent } }),
		fetch: vi.fn()
	} as unknown as Parameters<typeof GET>[0];
	try {
		return await GET(event);
	} catch (thrown) {
		if (isHttpError(thrown)) return new Response(null, { status: thrown.status });
		throw thrown;
	}
};

beforeEach(() => {
	repo.resolveRepoFromParams.mockReset().mockResolvedValue({
		git: { ctx: {}, repo: REPO_DID },
		view: { value: { declaration: { name: "squid" } } }
	});
	mirror.commitAtRef.mockReset().mockResolvedValue({ oid: COMMIT });
});

describe("GET /[handle]/[repo]/archive/[...ref]", () => {
	it("sends a branch to bobbin at the commit it is on, linking the commit for nix", async () => {
		const res = await call("refs%2Fheads%2Ffeat%2Funi.tar.gz");
		expect(mirror.commitAtRef).toHaveBeenCalledWith(
			{},
			REPO_DID,
			"refs/heads/feat/uni",
			expect.anything()
		);
		expect(res.status).toBe(302);
		const location = new URL(res.headers.get("location") ?? "");
		expect(location.origin + location.pathname).toBe(
			"https://bobbin.test/xrpc/org.tangled.temp.git.getArchive"
		);
		expect(Object.fromEntries(location.searchParams)).toEqual({
			repo: REPO_DID,
			ref: COMMIT,
			format: "tar.gz",
			prefix: "squid-feat-uni"
		});
		expect(res.headers.get("link")).toBe(
			`<https://tangled.test/${REPO_DID}/archive/${COMMIT}.tar.gz?prefix=squid-feat-uni>; rel="immutable"`
		);
		expect(res.headers.get("cache-control")).toBe("no-cache");
		expect(res.headers.get("vary")).toBeNull();
	});

	it("lets the url it links to be cached, since it names the commit and prefix", async () => {
		const first = await call("main.tar.gz?prefix=src");
		const link =
			/^<([^>]*)>; rel="immutable"$/.exec(first.headers.get("link") ?? "")?.[1] ?? "";
		expect(link).toBe(`https://tangled.test/${REPO_DID}/archive/${COMMIT}.tar.gz?prefix=src`);
		const pinned = await call(`${COMMIT}.tar.gz?prefix=src`);
		expect(pinned.headers.get("link")).toBe(first.headers.get("link"));
		expect(pinned.headers.get("cache-control")).toBe("public, max-age=86400");
	});

	it.each([`${COMMIT}.tar.gz?prefix=src`, "main.tar.gz"])(
		"never caches a redirect for a private archive at %s",
		async (path) => {
			repo.resolveRepoFromParams.mockResolvedValue({
				git: { ctx: {}, repo: REPO_DID },
				view: { value: { declaration: { name: "squid" }, visibility: "private" } }
			});
			const res = await call(path);
			expect(res.status).toBe(302);
			expect(res.headers.get("cache-control")).toBe("private, no-store");
		}
	);

	it.each([
		["without a prefix, which follows the repo name", `${COMMIT}.tar.gz`],
		["with an abbreviated hash", "6f1d3a2.tar.gz?prefix=src"]
	])("doesn't cache a commit %s", async (_, path) => {
		expect((await call(path)).headers.get("cache-control")).toBe("no-cache");
	});

	it("guesses zip for windows and varies on the user agent", async () => {
		const res = await call(`${COMMIT}?prefix=src`, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
		expect(new URL(res.headers.get("location") ?? "").searchParams.get("format")).toBe("zip");
		expect(res.headers.get("link")).toContain(`/archive/${COMMIT}.zip?prefix=src>`);
		expect(res.headers.get("cache-control")).toBe("no-cache");
		expect(res.headers.get("vary")).toBe("User-Agent");
	});

	it("404s a ref the mirror can't find", async () => {
		mirror.commitAtRef.mockResolvedValue(undefined);
		expect((await call("nope.tar.gz")).status).toBe(404);
	});

	it.each([
		[404, "RefNotFound"],
		[429, "RateLimitExceeded"]
	])("passes the mirror's %i through", async (status, name) => {
		mirror.commitAtRef.mockRejectedValue(
			new ClientResponseError({ status, data: { error: name } })
		);
		expect((await call("main.tar.gz")).status).toBe(status);
	});

	it("404s a malformed request without asking anyone", async () => {
		expect((await call("--output=x.tar.gz")).status).toBe(404);
		expect(repo.resolveRepoFromParams).not.toHaveBeenCalled();
	});
});
