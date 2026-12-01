import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import { spindleReader, SpindleSignIn } from "#lib/api/spindle.ts";
import type * as CiDefs from "#lib/api/lexicons/types/org/tangled/ci/defs.ts";
import type { PipelineSummary } from "#lib/components/repo/types.ts";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";

// event.push and pullRequest are still empty in the lexicons, so triggers are loose
const pushPipeline = (overrides: Record<string, unknown> = {}): CiDefs.Pipeline =>
	({
		id: "3mrf4wqyxv22",
		createdAt: "2026-08-04T09:00:00.000Z",
		repo: REPO_DID,
		commit: "6d78fffa9e429ff5a693fb0c275cd5cc2f84755d",
		trigger: {
			$type: "org.tangled.event.push",
			ref: "refs/heads/master",
			newSha: "6d78fffa",
			oldSha: "ebbd7e8d"
		},
		workflows: [
			{
				id: "build.yml",
				name: "build.yml",
				status: "success",
				startedAt: "2026-08-04T09:00:00.000Z",
				finishedAt: "2026-08-04T09:02:00.000Z"
			}
		],
		...overrides
	}) as unknown as CiDefs.Pipeline;

const jsonResponse = (body: unknown): Response =>
	new Response(JSON.stringify(body), {
		status: 200,
		headers: { "content-type": "application/json" }
	});

// the load event boiled down to what the loader actually reads
vi.mock("#lib/api/spindle.ts", async (importOriginal) => {
	const mod = await importOriginal<typeof import("#lib/api/spindle.ts")>();
	return { ...mod, spindleReader: vi.fn(mod.spindleReader) };
});

const makeEvent = ({
	spindle = "spindle.tangled.sh",
	search = "",
	isPrivate = false
}: {
	spindle?: string | null;
	search?: string;
	isPrivate?: boolean;
} = {}) => {
	const fetchMock = vi.fn<Fetch>();
	return {
		fetchMock,
		event: {
			url: new URL(`http://web.test/tangled.org/core/pipelines${search}`),
			fetch: fetchMock,
			depends: vi.fn(),
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: {
					spindle: spindle ?? undefined,
					repoDid: REPO_DID,
					knot: "knot.tangled.sh",
					private: isPrivate,
					ownerHandle: "tangled.org",
					name: "core"
				}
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

describe("pipelines load", () => {
	it("leaves a private repo's pipelines to the browser instead of calling them unindexed", async () => {
		const { event, fetchMock } = makeEvent({ isPrivate: true });
		const data = await runLoad(event);
		expect(fetchMock).not.toHaveBeenCalled();
		expect(await data.spindleInBrowser).toBe(true);
		expect(await data.spindleError).toBeNull();
		expect(await data.pipelines).toEqual([]);
	});

	it("short-circuits without a spindle", async () => {
		const { event, fetchMock } = makeEvent({ spindle: null });
		const data = await runLoad(event);
		expect(fetchMock).not.toHaveBeenCalled();
		expect(data.page).toBe(1);
		expect(await data.pageCount).toBe(1);
		expect(await data.pipelines).toEqual([]);
		expect(await data.total).toBe(0);
		expect(await data.filtered).toBe(false);
	});

	it("maps a real push run and marks the plain view unfiltered", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: [pushPipeline()], total: 1 }));

		const data = await runLoad(event);
		expect(data.page).toBe(1);
		expect(await data.pageCount).toBe(1);
		const pipelines = await data.pipelines;
		expect(pipelines).toHaveLength(1);
		expect(pipelines[0]).toMatchObject({
			trigger: { kind: "push", targetRef: "master" },
			workflows: [{ name: "build.yml", status: "success", duration: 120_000 }]
		});
		expect(await data.total).toBe(1);
		expect(await data.filtered).toBe(true);
	});

	it("tolerates a null pipelines array, which is what the spindle sends when empty", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: null, total: 0 }));
		const data = await runLoad(event);
		expect(await data.pipelines).toEqual([]);
	});

	it("drops runs that answer for a different repo", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			jsonResponse({
				pipelines: [
					pushPipeline(),
					pushPipeline({ id: "other", repo: "did:plc:someoneelse" })
				],
				total: 2
			})
		);
		const data = await runLoad(event);
		const pipelines = await data.pipelines;
		expect(pipelines.map((p: PipelineSummary) => p.id)).toEqual(["3mrf4wqyxv22"]);
	});

	it("hides runs awaiting approval and leaves them out of the total", async () => {
		const { event, fetchMock } = makeEvent();
		const blocked = (id: string) =>
			pushPipeline({
				id,
				workflows: [{ id: "build.yml", name: "build.yml", status: "blocked" }]
			});
		fetchMock.mockResolvedValue(
			jsonResponse({
				pipelines: [blocked("blocked-a"), pushPipeline(), blocked("blocked-b")],
				total: 3
			})
		);
		const data = await runLoad(event);
		const pipelines = await data.pipelines;
		expect(pipelines.map((p: PipelineSummary) => p.id)).toEqual(["3mrf4wqyxv22"]);
		expect(await data.total).toBe(1);
	});

	it("narrows by the query and counts what survived, not the spindle total", async () => {
		const { event, fetchMock } = makeEvent({ search: "?q=nope" });
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: [pushPipeline()], total: 5 }));
		const data = await runLoad(event);
		expect(await data.pipelines).toEqual([]);
		expect(await data.total).toBe(0);
		expect(await data.filtered).toBe(true);
	});

	it("says so instead of throwing when the spindle is down", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockRejectedValue(new Error("connection refused"));
		const data = await runLoad(event);
		expect(await data.pipelines).toEqual([]);
		expect(await data.spindleError).toBe("Could not reach spindle.tangled.sh");
	});

	it("asks a signed-out visitor to sign in instead of calling the spindle unreachable", async () => {
		vi.mocked(spindleReader).mockRejectedValueOnce(new SpindleSignIn());
		const { event } = makeEvent({ isPrivate: true });
		const data = await runLoad(event);
		expect(await data.spindleError).toBe("Sign in to see this repository's pipelines.");
		expect(await data.spindleInBrowser).toBe(false);
	});

	it("says the spindle hasn't indexed the repo when it answers RepoNotFound", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			new Response(
				JSON.stringify({ error: "RepoNotFound", message: "failed to access repository" }),
				{
					status: 404,
					headers: { "content-type": "application/json" }
				}
			)
		);
		const data = await runLoad(event);
		expect(await data.pipelines).toEqual([]);
		expect(await data.spindleError).toBe(
			"spindle.tangled.sh has not indexed this repository yet"
		);
	});

	it("tells a spindle error apart from an unreachable spindle", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			new Response(JSON.stringify({ error: "InternalServerError", message: "boom" }), {
				status: 500,
				headers: { "content-type": "application/json" }
			})
		);
		const data = await runLoad(event);
		expect(await data.spindleError).toBe(
			"spindle.tangled.sh couldn't list this repository's pipelines"
		);
	});

	it("streams fork labels for pulls that came from another repo", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock
			.mockResolvedValueOnce(
				jsonResponse({
					pipelines: [
						pushPipeline({
							trigger: {
								$type: "org.tangled.event.pullRequest",
								targetBranch: "master",
								sourceBranch: "fix",
								sourceSha: "c".repeat(40),
								sourceRepo: "did:plc:forkrepo"
							}
						})
					],
					total: 1
				})
			)
			.mockResolvedValueOnce(
				jsonResponse({
					output: {
						items: [
							{
								uri: "at://did:plc:forkrepo/org.tangled.repo.manifest/self",
								value: {
									$type: "org.tangled.repo.manifest",
									declaration: { owner: "did:plc:forkowner", name: "core" }
								}
							}
						]
					},
					data: {
						"did:plc:forkowner": {
							"org.tangled.repo.manifest:.repo": {
								"blue.microcosm.identity.resolveMiniDoc": { handle: "fork.example" }
							}
						}
					}
				})
			);

		const data = await runLoad(event);
		const pipelines = await data.pipelines;
		expect(pipelines[0].trigger).toMatchObject({ sourceRepo: "did:plc:forkrepo" });
		await expect(data.forkLabels).resolves.toEqual({ "did:plc:forkrepo": "fork.example/core" });
		// one call to the spindle, one to bobbin's enrich
		expect(fetchMock).toHaveBeenCalledTimes(2);
	});

	it("resolves nothing for same-repo pulls", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(
			jsonResponse({
				pipelines: [
					pushPipeline({
						trigger: {
							$type: "org.tangled.event.pullRequest",
							targetBranch: "master",
							sourceBranch: "fix",
							sourceSha: "c".repeat(40),
							sourceRepo: REPO_DID
						}
					})
				],
				total: 1
			})
		);

		const data = await runLoad(event);
		const pipelines = await data.pipelines;
		expect(pipelines[0].trigger).not.toHaveProperty("sourceRepo");
		await expect(data.forkLabels).resolves.toEqual({});
		expect(fetchMock).toHaveBeenCalledTimes(1);
	});
	it("paginates pipelines across pages", async () => {
		const { event, fetchMock } = makeEvent({ search: "?page=2" });
		const allPipelines = Array.from({ length: 35 }, (_, i) =>
			pushPipeline({ id: `pipe-${i}` })
		);
		fetchMock.mockResolvedValue(
			jsonResponse({
				pipelines: allPipelines,
				total: 35
			})
		);

		const data = await runLoad(event);
		expect(data.page).toBe(2);
		expect(await data.pageCount).toBe(2);

		const url = new URL(new Request(fetchMock.mock.calls[0][0]).url);
		expect(url.searchParams.get("limit")).toBe("60");

		const pipelines = await data.pipelines;
		expect(pipelines).toHaveLength(5);
		expect(pipelines[0].id).toBe("pipe-30");
		expect(pipelines[4].id).toBe("pipe-34");
	});

	it("falls back to page 1 for invalid page numbers", async () => {
		const { event, fetchMock } = makeEvent({ search: "?page=0" });
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: [pushPipeline()], total: 1 }));

		const data = await runLoad(event);
		expect(data.page).toBe(1);
		expect(await data.pageCount).toBe(1);

		const url = new URL(new Request(fetchMock.mock.calls[0][0]).url);
		expect(url.searchParams.get("limit")).toBe("30");
	});

	it("clamps pageCount to the 250-fetch ceiling", async () => {
		const { event, fetchMock } = makeEvent({ search: "?page=1" });
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: [pushPipeline()], total: 400 }));

		const data = await runLoad(event);
		expect(await data.pageCount).toBe(8);
	});
});
