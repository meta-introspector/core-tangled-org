import { afterEach, describe, expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";
import type { RepoInfo } from "#lib/components/repo/types.ts";

const spindle = vi.hoisted(() => ({ fetch: undefined as unknown as Fetch }));

vi.mock("#lib/api/spindle.ts", async (original) => {
	const mod = await original<typeof import("#lib/api/spindle.ts")>();
	return {
		...mod,
		spindleReader: vi.fn(async () =>
			mod.createSpindleClient("spindle.example.com", spindle.fetch)
		)
	};
});

const { fetchCommitStatuses } = await import("#lib/api/commitStatuses.ts");

const repo = (isPrivate: boolean): RepoInfo =>
	({
		uri: "at://did:plc:alice/org.tangled.repo.manifest/self",
		rkey: "self",
		name: "secret",
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.test",
		repoDid: "did:plc:repo",
		knot: "knot.test",
		spindle: "spindle.example.com",
		private: isPrivate
	}) as RepoInfo;

const sha = "9f2c1ab4d8e7350f6b1c2d9e4a5b6c7d8e9f0a1b";

afterEach(() => vi.unstubAllGlobals());

describe("fetchCommitStatuses", () => {
	it("asks the web's endpoint for a public repo", async () => {
		const web = vi.fn<Fetch>(async () => Response.json({}));
		vi.stubGlobal("fetch", web);
		await fetchCommitStatuses(repo(false), [sha]);
		expect(String(web.mock.calls[0][0])).toBe(`/alice.test/secret/commit-statuses?sha=${sha}`);
	});

	it("asks a private repo's spindle from the browser, since the web's server can't read it", async () => {
		const web = vi.fn<Fetch>(async () => Response.json({}));
		vi.stubGlobal("fetch", web);
		spindle.fetch = vi.fn<Fetch>(async () =>
			Response.json({
				pipelines: [
					{
						id: "3lz",
						repo: "did:plc:repo",
						commit: sha,
						trigger: {
							$type: "org.tangled.ci.trigger.manual",
							repo: "did:plc:repo",
							commit: sha
						},
						workflows: [{ id: "build", name: "build", status: "success" }]
					}
				],
				total: 1
			})
		);
		const statuses = await fetchCommitStatuses(repo(true), [sha]);
		expect(web).not.toHaveBeenCalled();
		const [input] = vi.mocked(spindle.fetch).mock.calls[0];
		expect(new URL(input instanceof Request ? input.url : String(input)).pathname).toBe(
			"/xrpc/org.tangled.ci.queryPipelines"
		);
		expect(Object.keys(statuses)).toEqual([sha]);
	});
});
