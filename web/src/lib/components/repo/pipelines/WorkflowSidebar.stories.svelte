<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import WorkflowSidebar from "./WorkflowSidebar.svelte";
	import { pipelines, runningWorkflowLog, workflowLog } from "$fixtures/pipelines";

	const run = pipelines[0];

	const { Story } = defineMeta({
		title: "Repo/Pipelines/WorkflowSidebar",
		component: WorkflowSidebar,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			pipelineId: run.id,
			workflows: run.workflows,
			active: "test",
			createdAt: run.createdAt
		}
	});
</script>

<script lang="ts">
	import WorkflowSteps from "./WorkflowSteps.svelte";
</script>

<Story name="Default" />
<!-- failed run showing error badge in sidebar -->
<Story
	name="Mixed outcomes"
	args={{ workflows: pipelines[1].workflows, active: "test", createdAt: pipelines[1].createdAt }}
/>
<!-- the step rail nests inside the active card, below its divider, at the width of the real column.
     a running workflow shows it straight away -->
<Story name="With steps">
	{#snippet template(args)}
		<div class="w-60">
			<WorkflowSidebar {...args}>
				{#snippet activeExtra()}
					<WorkflowSteps steps={runningWorkflowLog} workflowStatus="running" />
				{/snippet}
			</WorkflowSidebar>
		</div>
	{/snippet}
</Story>
<!-- a run that was already over folds its rail away, and the card unfolds it when pressed -->
<Story
	name="Finished, folded"
	args={{
		workflows: pipelines[2].workflows,
		pipelineId: pipelines[2].id,
		active: "test",
		createdAt: pipelines[2].createdAt
	}}
>
	{#snippet template(args)}
		<div class="w-60">
			<WorkflowSidebar {...args}>
				{#snippet activeExtra()}
					<WorkflowSteps steps={workflowLog} workflowStatus="success" />
				{/snippet}
			</WorkflowSidebar>
		</div>
	{/snippet}
</Story>
