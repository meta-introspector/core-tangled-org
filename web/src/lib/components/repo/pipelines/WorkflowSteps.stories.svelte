<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import WorkflowSteps from "./WorkflowSteps.svelte";
	import {
		workflowLog,
		runningWorkflowLog,
		failedWorkflowLog,
		cancelledWorkflowLog,
		createWorkflowRun
	} from "$fixtures/pipelines";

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
	import WorkflowRunReplay from "../../../../../.storybook/WorkflowRunReplay.svelte";
	import { createLogAccumulator, type LogStep } from "./logs";

	// a step's start and its end land in different flushes, and the accumulator
	// fills the same step object both times, which is where the rail used to stop
	// noticing the step had finished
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

<!-- a finished successful run: every step done, every duration shown, and nothing
     animating — the states were settled before the rail ever appeared -->
<Story name="Default" />

<!-- a run mid-flight: the last step shimmers and its duration stays hidden until it finishes -->
<Story name="Running" args={{ steps: runningWorkflowLog, workflowStatus: "running" }} />

<!-- a run that died on its last step -->
<Story name="Failed" args={{ steps: failedWorkflowLog, workflowStatus: "failed" }} />

<!-- killed mid-step: the open step never got an end frame -->
<Story name="Cancelled" args={{ steps: cancelledWorkflowLog, workflowStatus: "cancelled" }} />

<!-- interactive rows: selecting a step logs which one, for the sidebar's click-to-jump wiring -->
<Story
	name="Selectable"
	args={{
		steps: workflowLog,
		workflowStatus: "success",
		onselect: (id: number) => console.log("select step", id)
	}}
/>

<!-- the step ends a flush after it started, the way a live run really arrives -->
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

<!-- the rail filling in on a live run: every tick pops as its step closes -->
<Story name="Run passing">
	{#snippet template()}
		<WorkflowRunReplay create={() => createWorkflowRun()}>
			{#snippet children({ steps, status })}
				<WorkflowSteps {steps} workflowStatus={status} />
			{/snippet}
		</WorkflowRunReplay>
	{/snippet}
</Story>

<!-- a live run that dies on "run tests". the spindle starts nothing after a failed
     step, so a run never shows more than one cross -->
<Story name="Run failing midway">
	{#snippet template()}
		<WorkflowRunReplay create={() => createWorkflowRun({ failAt: 3 })}>
			{#snippet children({ steps, status })}
				<WorkflowSteps {steps} workflowStatus={status} />
			{/snippet}
		</WorkflowRunReplay>
	{/snippet}
</Story>

<!-- everything fails: the very first step dies, so the run is one cross and nothing else -->
<Story name="Run failing at the first step">
	{#snippet template()}
		<WorkflowRunReplay create={() => createWorkflowRun({ failAt: 0 })}>
			{#snippet children({ steps, status })}
				<WorkflowSteps {steps} workflowStatus={status} />
			{/snippet}
		</WorkflowRunReplay>
	{/snippet}
</Story>

<!-- killed while "run tests" was open: that step never closes, so it keeps no duration -->
<Story name="Run cancelled">
	{#snippet template()}
		<WorkflowRunReplay create={() => createWorkflowRun({ cancelAt: 3 })}>
			{#snippet children({ steps, status })}
				<WorkflowSteps {steps} workflowStatus={status} />
			{/snippet}
		</WorkflowRunReplay>
	{/snippet}
</Story>

<!-- joining a run already in flight: the steps that were already over sit there, and
     only the ones that close while you watch pop -->
<Story name="Run joined mid-flight">
	{#snippet template()}
		<WorkflowRunReplay create={() => createWorkflowRun()} from={9}>
			{#snippet children({ steps, status })}
				<WorkflowSteps {steps} workflowStatus={status} />
			{/snippet}
		</WorkflowRunReplay>
	{/snippet}
</Story>
