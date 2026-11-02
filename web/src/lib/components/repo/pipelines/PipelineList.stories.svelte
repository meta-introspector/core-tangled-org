<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { PlayContext } from "#storybook/play.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import PipelineList from "#lib/components/repo/pipelines/PipelineList.svelte";
	import { pipelines } from "#fixtures/pipelines.ts";
	import { expect, fn, waitFor } from "storybook/test";

	const ownerDid = "did:plc:owner";

	const owner = { auth: { accounts: [{ did: ownerDid, handle: "tangled.org" }] } };

	const repoDid = "did:plc:repo";
	const refreshes = fn();
	const installPipelineRefresh = () =>
		installFetch((url) => {
			refreshes(url.href);
			const running = pipelines[0];
			return Response.json({
				pipelines: [
					{
						id: running.id,
						commit: running.sha,
						repo: repoDid,
						createdAt: running.createdAt,
						trigger: {
							newSha: running.sha,
							oldSha: "0".repeat(40),
							ref: "refs/heads/master"
						},
						workflows: running.workflows.map((workflow) => ({
							id: workflow.name,
							name: workflow.name,
							status: "success",
							startedAt: "2026-08-04T09:00:00Z",
							finishedAt: "2026-08-04T09:01:00Z"
						}))
					}
				],
				total: 1
			});
		});

	const liveStatuses = async ({ canvas }: PlayContext) => {
		refreshes.mockClear();
		document.dispatchEvent(new Event("visibilitychange"));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "3/3 passed" })).toBeInTheDocument()
		);
		expect(refreshes).toHaveBeenCalledOnce();
		expect(refreshes.mock.calls[0][0]).toContain("org.tangled.ci.queryPipelines");
		expect(refreshes.mock.calls[0][0]).toContain(`repo=${encodeURIComponent(repoDid)}`);
	};

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineList",
		component: PipelineList,
		tags: ["autodocs"],
		parameters: { auth: false },
		beforeEach: installPipelineRefresh,
		args: {
			ownerHandle: "tangled.org",
			ownerDid,
			repoName: "core",
			pipelines
		}
	});
</script>

<Story name="Default" />
<Story name="Empty" args={{ pipelines: [] }} parameters={owner} />
<Story name="Empty visitor" args={{ pipelines: [] }} />
<Story name="Filtered out" args={{ pipelines: [], filtered: true }} />
<Story
	name="Live statuses"
	args={{ spindle: "spindle.example.test", repoDid, pipelines: [pipelines[0]] }}
	play={liveStatuses}
/>
