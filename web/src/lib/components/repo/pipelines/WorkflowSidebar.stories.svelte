<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import WorkflowSidebar from "./WorkflowSidebar.svelte";
	import { pipelines } from "./mock";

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

<Story name="Default" />
<!-- the story shows a failed run, with an error badge in the sidebar -->
<Story
	name="Mixed outcomes"
	args={{ workflows: pipelines[1].workflows, active: "test", createdAt: pipelines[1].createdAt }}
/>
