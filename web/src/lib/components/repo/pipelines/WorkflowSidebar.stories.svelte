<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import WorkflowSidebar from "./WorkflowSidebar.svelte";
	import { pipelines, runningWorkflowLog } from "$fixtures/pipelines";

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
<!-- the step rail nests inside the active card, below its divider, at the width of the real column -->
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
