import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import type * as Pipeline from "$lib/api/lexicons/types/sh/tangled/ci/pipeline";
import type { PipelineSummary } from "$lib/components/repo/types";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";

// SAFETY: the literal below covers every required field of Pipeline.Main; the spread of a
// Partial override is what stops TS from seeing that.
const pushPipeline = (overrides: Partial<Pipeline.Main> = {}): Pipeline.Main =>
	({
		id: "3mrf4wqyxv22",
		createdAt: "2026-08-04T09:00:00.000Z",
		repo: REPO_DID,
		commit: "6d78fffa9e429ff5a693fb0c275cd5cc2f84755d",
		trigger: {
			$type: "sh.tangled.ci.trigger#push",
			newSha: "6d78fffa",
			oldSha: "ebbd7e8d",
			ref: "refs/heads/master"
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
	}) as Pipeline.Main;

const jsonResponse = <TBody>(body: TBody): Response =>
	new Response(JSON.stringify(body), {
		status: 200,
		headers: { "content-type": "application/json" }
	});

// the load event reduced to the members that the loader reads
const makeEvent = ({
	spindle = "spindle.tangled.sh",
	search = ""
}: {
	spindle?: string | null;
	search?: string;
} = {}) => {
	const fetchMock = vi.fn<typeof fetch>();
	return {
		fetchMock,
		// SAFETY: the loader only reads the url, fetch and parent members stubbed here.
		event: {
			url: new URL(`http://web.test/tangled.org/core/pipelines${search}`),
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: {
					spindle: spindle ?? undefined,
					repoDid: REPO_DID,
					ownerHandle3: "tangled.org",
					name: "core"
				}
			})
		} as never
	};
};

// the PageLoad return type includes void, but this loader always gives a result
const runLoad = async (event: never) => {
	const data = await load(event);
	expect(data).toBeDefined();
	return data!;
};

describe("pipelines load", () => {
	it("short-circuits without a spindle", async () => {
		const { event, fetchMock } = makeEvent({ spindle: null });
		const data = await runLoad(event);
		expect(fetchMock).not.toHaveBeenCalled();
		expect(data).toMatchObject({
			pipelines: [],
			total: 0,
			filtered: false,
			spindleError: null
		});
	});

	it("maps a real push run and marks the plain view unfiltered", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: [pushPipeline()], total: 1 }));

		const data = await runLoad(event);
		expect(data.pipelines).toHaveLength(1);
		expect(data.pipelines[0]).toMatchObject({
			trigger: { kind: "push", targetRef: "master" },
			workflows: [{ name: "build.yml", status: "success", duration: 120_000 }]
		});
		expect(data.total).toBe(1);
		// the setup steps belong to a repo that never ran a pipeline. when runs exist,
		// the flag only has to keep the steps hidden
		expect(data.filtered).toBe(true);
	});

	it("tolerates a null pipelines array, which is what the spindle sends when empty", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: null, total: 0 }));
		const data = await runLoad(event);
		expect(data.pipelines).toEqual([]);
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
		expect(data.pipelines.map((p: PipelineSummary) => p.id)).toEqual(["3mrf4wqyxv22"]);
	});

	it("narrows by the query and counts what survived, not the spindle total", async () => {
		const { event, fetchMock } = makeEvent({ search: "?q=nope" });
		fetchMock.mockResolvedValue(jsonResponse({ pipelines: [pushPipeline()], total: 5 }));
		const data = await runLoad(event);
		expect(data.pipelines).toEqual([]);
		expect(data.total).toBe(0);
		expect(data.filtered).toBe(true);
	});

	it("says so instead of throwing when the spindle is down", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock.mockRejectedValue(new Error("connection refused"));
		const data = await runLoad(event);
		expect(data).toMatchObject({
			pipelines: [],
			spindleError: "Could not reach spindle.tangled.sh"
		});
	});

	it("streams fork labels for pulls that came from another repo", async () => {
		const { event, fetchMock } = makeEvent();
		fetchMock
			.mockResolvedValueOnce(
				jsonResponse({
					pipelines: [
						pushPipeline({
							trigger: {
								$type: "sh.tangled.ci.trigger#pullRequest",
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
								uri: "at://did:plc:forkowner/sh.tangled.repo/core",
								value: {
									$type: "sh.tangled.repo",
									knot: "knot.test",
									name: "core",
									repoDid: "did:plc:forkrepo"
								}
							}
						]
					},
					data: {
						"did:plc:forkowner": {
							"sh.tangled.repo:.repo": {
								"blue.microcosm.identity.resolveMiniDoc": { handle: "fork.example" }
							}
						}
					}
				})
			);

		const data = await runLoad(event);
		expect(data.pipelines[0].trigger).toMatchObject({ sourceRepo: "did:plc:forkrepo" });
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
							$type: "sh.tangled.ci.trigger#pullRequest",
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
		expect(data.pipelines[0].trigger).not.toHaveProperty("sourceRepo");
		await expect(data.forkLabels).resolves.toEqual({});
		expect(fetchMock).toHaveBeenCalledTimes(1);
	});
});
