<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { pipelines } from "#fixtures/pipelines.ts";
	import WorkflowRunView from "#lib/components/repo/pipelines/WorkflowRunView.svelte";

	const pipeline = pipelines[0];
	const workflow = pipeline.workflows[0];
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
