<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import PipelineList from "./PipelineList.svelte";
	import { pipelines } from "$fixtures/pipelines";
	import { expect, fn, waitFor } from "storybook/test";

	const ownerDid = "did:plc:owner";

	const owner = { auth: { accounts: [{ did: ownerDid, handle: "tangled.org" }] } };

	const repoDid = "did:plc:repo";
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;
	const refreshes = fn();
	const installPipelineRefresh = () => {
		const originalFetch = window.fetch;
		window.fetch = async (input) => {
			refreshes(String(input instanceof Request ? input.url : input));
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
		};
		return () => (window.fetch = originalFetch);
	};

	const liveStatuses = async ({ canvas }: PlayContext) => {
		refreshes.mockClear();
		document.dispatchEvent(new Event("visibilitychange"));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "3/3 passed" })).toBeInTheDocument()
		);
		expect(refreshes).toHaveBeenCalledOnce();
		expect(refreshes.mock.calls[0][0]).toContain("sh.tangled.ci.queryPipelines");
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

<Story name="Default" asChild>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" {pipelines} />
</Story>
<!-- no runs at all: the setup steps -->
<Story name="Empty" asChild parameters={owner}>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} />
</Story>
<Story name="Empty visitor" asChild>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} />
</Story>
<!-- runs exist, none match the trigger filter -->
<Story name="Filtered out" asChild>
	<PipelineList ownerHandle="tangled.org" {ownerDid} repoName="core" pipelines={[]} filtered />
</Story>
<Story
	name="Live statuses"
	args={{ spindle: "spindle.example.test", repoDid, pipelines: [pipelines[0]] }}
	play={liveStatuses}
/>
