<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, waitFor } from "storybook/test";
	import WorkflowSteps from "#lib/components/repo/pipelines/WorkflowSteps.svelte";
	import {
		workflowLog,
		runningWorkflowLog,
		failedWorkflowLog,
		cancelledWorkflowLog,
		createWorkflowRun,
		type WorkflowRun
	} from "#fixtures/pipelines.ts";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowSteps",
		component: WorkflowSteps,
		tags: ["autodocs"],
		args: {
			steps: workflowLog,
			workflowStatus: "success"
		}
	});
</script>

<script lang="ts">
	import WorkflowRunReplay from "#storybook/WorkflowRunReplay.svelte";
	import { createLogAccumulator, type LogStep } from "#lib/components/repo/pipelines/logs.ts";

	const finishing = () => {
		const accumulator = createLogAccumulator();
		const at = (seconds: number) =>
			new Date(Date.parse("2026-08-04T09:00:00Z") + seconds * 1000).toISOString();
		accumulator.push({
			kind: "control",
			control: {
				time: at(0),
				workflow: "build",
				step: 0,
				content: "run tests",
				status: "start"
			}
		});
		let steps = $state.raw<LogStep[]>([...accumulator.steps]);
		$effect(() => {
			const timer = setTimeout(() => {
				accumulator.push({
					kind: "control",
					control: {
						time: at(14),
						workflow: "build",
						step: 0,
						content: "",
						status: "end"
					}
				});
				steps = [...accumulator.steps];
			}, 50);
			return () => clearTimeout(timer);
		});
		return {
			get steps() {
				return steps;
			}
		};
	};

	const twoFlush = finishing();
</script>

<Story name="Default" />

<Story name="Running" args={{ steps: runningWorkflowLog, workflowStatus: "running" }} />

<Story name="Failed" args={{ steps: failedWorkflowLog, workflowStatus: "failed" }} />

<Story name="Cancelled" args={{ steps: cancelledWorkflowLog, workflowStatus: "cancelled" }} />

<Story name="Selectable" args={{ onselect: fn() }} />

<Story
	name="Finishing mid-stream"
	args={{ workflowStatus: "running" }}
	play={async ({ canvas }) => {
		await waitFor(() => expect(canvas.getByText("14s")).toBeVisible());
	}}
>
	{#snippet template(args)}
		<WorkflowSteps {...args} steps={twoFlush.steps} />
	{/snippet}
</Story>

{#snippet replay(create: () => WorkflowRun, from?: number)}
	<WorkflowRunReplay {create} {from}>
		{#snippet children({ steps, status })}
			<WorkflowSteps {steps} workflowStatus={status} />
		{/snippet}
	</WorkflowRunReplay>
{/snippet}

<Story name="Run passing">
	{#snippet template()}
		{@render replay(() => createWorkflowRun())}
	{/snippet}
</Story>

<Story name="Run failing midway">
	{#snippet template()}
		{@render replay(() => createWorkflowRun({ failAt: 3 }))}
	{/snippet}
</Story>

<Story name="Run failing at the first step">
	{#snippet template()}
		{@render replay(() => createWorkflowRun({ failAt: 0 }))}
	{/snippet}
</Story>

<Story name="Run cancelled">
	{#snippet template()}
		{@render replay(() => createWorkflowRun({ cancelAt: 3 }))}
	{/snippet}
</Story>

<Story name="Run joined mid-flight">
	{#snippet template()}
		{@render replay(() => createWorkflowRun(), 9)}
	{/snippet}
</Story>
