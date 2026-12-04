<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import { pipelines } from "#fixtures/pipelines.ts";
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";

	const pipeline = pipelines[0];
	const workflow = pipeline.workflows[0];
	const failed = pipelines[1];
	const failedWorkflow = { ...failed.workflows[1], name: "deploy-gcp-dev.yml" };
	const failedPipeline = {
		...failed,
		workflows: [failed.workflows[0], failedWorkflow, failed.workflows[2]]
	};
	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowRunView",
		component: WorkflowRunView,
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
		await expect(args.retry).toHaveBeenCalledWith(undefined);
		await expect(args.retry).toHaveBeenCalledOnce();
	}}
/>

<Story
	name="Retry a single workflow"
	args={{
		pipeline: failedPipeline,
		workflow: failedWorkflow,
		retry: fn(() => new Promise<string>(() => {}))
	}}
	play={async ({ canvas, args }) => {
		const options = await canvas.findByRole("button", { name: "Retry options" });
		await userEvent.click(options);
		const retryWorkflow = await canvas.findByRole("menuitem", {
			name: `Retry ${failedWorkflow.name}`
		});
		await expect(args.retry).not.toHaveBeenCalled();
		await userEvent.click(retryWorkflow);
		await expect(args.retry).toHaveBeenCalledWith(failedWorkflow.name);
		await expect(args.retry).toHaveBeenCalledOnce();
		await expect(canvas.getByTestId("retryPipeline")).toBeDisabled();
		await expect(options).toBeDisabled();
	}}
/>

<Story
	name="Retry a finished workflow while the pipeline runs"
	args={{ retry: fn(() => new Promise<string>(() => {})) }}
	play={async ({ canvas, args }) => {
		await expect(await canvas.findByTestId("retryPipeline")).toBeDisabled();
		const options = canvas.getByRole("button", { name: "Retry options" });
		options.focus();
		await userEvent.keyboard("{ArrowDown}");
		const retryWorkflow = await canvas.findByRole("menuitem", {
			name: `Retry ${workflow.name}`
		});
		await waitFor(() => expect(retryWorkflow).toHaveFocus());
		await userEvent.keyboard("{Escape}");
		await waitFor(() => expect(options).toHaveFocus());
		await userEvent.keyboard("{ArrowDown}");
		await waitFor(() => expect(retryWorkflow).toHaveFocus());
		await userEvent.keyboard("{Enter}");
		await expect(args.retry).toHaveBeenCalledWith(workflow.name);
	}}
/>

<Story
	name="No retry while the workflow is running"
	args={{ workflow: pipeline.workflows[1], retry: fn(async () => "3mretried") }}
	play={async ({ canvas }) => {
		await canvas.findAllByText(pipeline.workflows[1].name, { selector: "[title]" });
		await expect(canvas.queryByTestId("retryPipeline")).toBeNull();
		await expect(canvas.queryByRole("button", { name: "Retry options" })).toBeNull();
	}}
/>
