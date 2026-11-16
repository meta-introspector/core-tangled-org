<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import { pipelines } from "#fixtures/pipelines.ts";
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";
	import { viewportFrame } from "#lib/components/repo/pipelines/stories/frame.ts";

	const pipeline = pipelines[0];
	const workflow = pipeline.workflows[0];
	const failed = pipelines[1];
	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowRunView",
		component: WorkflowRunView,
		decorators: [viewportFrame()],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			spindle: "https://spindle.example.test",
			repoDid: "did:plc:repo",
			pipeline,
			workflow
		}
	});
</script>

<Story name="Skeleton fixture" />

<Story
	name="Retry a finished run"
	args={{ pipeline: failed, workflow: failed.workflows[1], retry: fn(async () => "3mretried") }}
	play={async ({ canvas, args }) => {
		await userEvent.click(await canvas.findByTestId("retryPipeline"));
		await waitFor(() => expect(args.retry).toHaveBeenCalledOnce());
	}}
/>

<Story
	name="No retry while running"
	args={{ retry: fn(async () => "3mretried") }}
	play={async ({ canvas }) => {
		await canvas.findByText(workflow.name, { selector: "[title]" });
		await expect(canvas.queryByTestId("retryPipeline")).toBeNull();
	}}
/>
