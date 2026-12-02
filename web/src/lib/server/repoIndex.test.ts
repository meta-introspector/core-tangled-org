import { describe, expect, it, vi } from "vitest";
import { loadRepoBlob } from "#lib/server/blob.ts";
import { loadRepoIndex, loadRepoTree, type RepoParent } from "#lib/server/repoIndex.ts";
import type { Fetch } from "#lib/fetch.ts";

const { fetch } = vi.hoisted(() => ({ fetch: vi.fn<Fetch>() }));
vi.mock("$app/server", () => ({ getRequestEvent: () => ({ fetch }) }));

const parent: RepoParent = {
	publicConfig: { bobbinUrl: "https://bobbin.test" },
	repo: {
		uri: "at://did:plc:reef/org.tangled.repo.manifest/self",
		rkey: "self",
		name: "reef",
		ownerHandle: "alice.test",
		ownerDid: "did:plc:alice",
		repoDid: "did:plc:reef",
		knot: "knot.test",
		private: false,
		git: { defaultBranch: "main", isEmpty: false, languages: [] }
	}
};
const event = { params: { handle: "alice.test", repo: "reef" }, url: new URL("https://web.test/") };

describe("loadRepoTree", () => {
	it.each([
		[404, "PathNotFound"],
		[429, "RateLimitExceeded"],
		[502, "UpstreamFailed"],
		[504, "UpstreamTimeout"]
	] as const)("preserves %i %s", async (status, error) => {
		fetch.mockResolvedValue(Response.json({ error }, { status }));
		await expect(loadRepoTree(event, parent, "main", "src").tree).rejects.toMatchObject({
			status
		});
	});

	it("redirects only a path the mirror identified as a non-tree", async () => {
		fetch.mockResolvedValue(Response.json({ error: "NotATree" }, { status: 404 }));
		await expect(loadRepoTree(event, parent, "main", "file").tree).rejects.toMatchObject({
			status: 307,
			location: "/alice.test/reef/blob/main/file"
		});
	});

	it("keeps an empty tree and asks for decoration", async () => {
		fetch.mockResolvedValue(Response.json({ entries: [] }));
		await expect(loadRepoTree(event, parent, "main", "src").tree).resolves.toMatchObject({
			files: []
		});
		expect(
			new URL(String(fetch.mock.lastCall?.[0])).searchParams.get("includeLastCommit")
		).toBe("true");
	});
});

describe("loadRepoIndex", () => {
	it.each([
		["not-synced", "RepoNotFound", "RepoNotFound", "RepoNotFound"],
		["not-synced", "RefNotFound", "RepoNotFound", "RepoNotFound"],
		["empty", "RefNotFound", "RefNotFound", null],
		["error", "RefNotFound", "RepoNotFound", "UpstreamUnavailable"]
	] as const)(
		"loads %s when the mirror replies %s / %s / %s",
		async (availability, tree, log, branches) => {
			const replies: Record<string, string | null> = {
				getTree: tree,
				listCommitsByRef: log,
				listBranches: branches
			};
			fetch.mockImplementation(async (input) => {
				const endpoint = new URL(String(input)).pathname.split(".").at(-1)!;
				const error = replies[endpoint];
				if (error === null) return Response.json({ branches: [], total: 0 });
				if (error === "UpstreamUnavailable")
					return Response.json({ error }, { status: 502 });
				return Response.json({ error: error ?? "RefNotFound" }, { status: 404 });
			});
			const repo = { ...(await parent.repo), git: { defaultBranch: "main", isEmpty: true } };
			await expect(loadRepoIndex({ ...parent, repo }).content).resolves.toMatchObject({
				availability
			});
		}
	);

	it.each([429, 503])(
		"waits on %i from just one overview call, then loads all sections",
		async (status) => {
			let overloaded = true;
			fetch.mockImplementation(async (input) => {
				const endpoint = new URL(String(input)).pathname.split(".").at(-1);
				switch (endpoint) {
					case "getTree":
						return overloaded
							? Response.json(
									{ error: status === 429 ? "RateLimitExceeded" : "Overloaded" },
									{ status, headers: { "Retry-After": "5" } }
								)
							: Response.json({ entries: [] });
					case "listBranches":
						return Response.json({ branches: [] });
					case "listCommitsByRef":
						return Response.json({ commits: [] });
					case "listTags":
						return Response.json({ tags: [] });
					case "getRef":
						return Response.json({ totalCommits: 0 });
					default:
						throw new Error(`Unexpected request: ${String(input)}`);
				}
			});

			const content = await loadRepoIndex(parent).content;
			expect(content?.availability).toBe("retrying");
			expect(content?.retryAfter).toBe(5_000);
			overloaded = false;
			await expect(loadRepoIndex(parent).content).resolves.toMatchObject({
				availability: "ok",
				files: { status: "loaded" }
			});
		}
	);

	it.each([false, true])(
		"keeps partial content when the tree fails (branches fail: %s)",
		async (branchesFail) => {
			fetch.mockImplementation(async (input) => {
				const endpoint = new URL(String(input)).pathname.split(".").at(-1);
				switch (endpoint) {
					case "getTree":
						return Response.json({ error: "UpstreamFailed" }, { status: 502 });
					case "listBranches":
						return branchesFail
							? Response.json({ error: "UpstreamFailed" }, { status: 502 })
							: Response.json({ branches: [] });
					case "listCommitsByRef":
						return Response.json({ commits: [] });
					case "getRef":
						return Response.json({ totalCommits: 0 });
					case "listTags":
						return Response.json({ tags: [] });
					default:
						throw new Error(`Unexpected request: ${String(input)}`);
				}
			});

			await expect(loadRepoIndex(parent).content).resolves.toMatchObject({
				availability: "ok",
				files: { status: "failed" },
				commits: { status: "loaded", value: [] },
				branches: branchesFail ? { status: "failed" } : { status: "loaded", value: [] }
			});
		}
	);

	it("returns 404 for an unknown ref in a tag-only repository", async () => {
		fetch.mockImplementation(async (input) => {
			const url = new URL(String(input));
			if (url.pathname.endsWith("getTree"))
				return Response.json({ error: "RefNotFound" }, { status: 404 });
			if (url.pathname.endsWith("listTags")) return Response.json({ tags: [{ name: "v1" }] });
			if (url.pathname.endsWith("listBranches")) return Response.json({ branches: [] });
			return Response.json({});
		});
		await expect(
			loadRepoIndex(parent, "other", { requireRef: true }).content
		).rejects.toMatchObject({ status: 404 });
	});

	it.each([
		[404, "RefNotFound"],
		[502, "UpstreamFailed"]
	] as const)("preserves %i %s even when other refs exist", async (status, error) => {
		fetch.mockImplementation(async (input) => {
			const url = new URL(String(input));
			if (url.pathname.endsWith("getTree")) return Response.json({ error }, { status });
			if (url.pathname.endsWith("listBranches"))
				return Response.json({ branches: [{ name: "main", committer: {} }] });
			return Response.json({});
		});
		await expect(
			loadRepoIndex(parent, "other", { requireRef: true }).content
		).rejects.toMatchObject({ status });
	});
});

it("keeps the blob page's last-commit panel decorated", async () => {
	fetch
		.mockResolvedValueOnce(
			Response.json({ mode: "0100644", size: 2, lastCommit: { hash: "abc", message: "hi" } })
		)
		.mockResolvedValueOnce(new Response("hi"));
	await expect(loadRepoBlob(event, parent, "main", "file")).resolves.toMatchObject({
		lastCommit: { hash: "abc" }
	});
	const calls = fetch.mock.calls.slice(-2).map(([input]) => new URL(String(input)));
	expect(calls[0].searchParams.get("includeLastCommit")).toBe("true");
	expect(calls[1].searchParams.has("includeLastCommit")).toBe(false);
});
