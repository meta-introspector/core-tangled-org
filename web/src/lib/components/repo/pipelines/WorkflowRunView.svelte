<script lang="ts">
	import type { PipelineSummary, WorkflowSummary } from "$lib/components/repo/types";
	import PipelineCardContent from "$lib/components/repo/pipelines/PipelineCardContent.svelte";
	import WorkflowView from "$lib/components/repo/pipelines/WorkflowView.svelte";
	import { isLive } from "$lib/components/repo/pipelines/pipeline";
	import { LogStream } from "$lib/components/repo/pipelines/logStream.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	// the log stream's effects need a sync context, so the page awaits before rendering this
	interface Props {
		ownerHandle: string;
		repoName: string;
		spindle: string;
		pipeline: PipelineSummary;
		workflow: WorkflowSummary;
	}

	let { ownerHandle, repoName, spindle, pipeline, workflow }: Props = $props();

	const stream = $derived(
		new LogStream({
			host: spindle,
			pipeline: pipeline.id,
			workflow: workflow.name,
			live: isLive(workflow.status)
		})
	);

	$effect(() => {
		const current = stream;
		current.open();
		return () => current.destroy();
	});
</script>

<TabPanel padded={false} class="flex flex-col gap-2 p-4">
	<PipelineCardContent {ownerHandle} {repoName} {pipeline} link={true} />
</TabPanel>

<div class="mt-2">
	<WorkflowView
		{ownerHandle}
		{repoName}
		{pipeline}
		{workflow}
		steps={stream.steps}
		status={stream.status}
		error={stream.error}
	/>
</div>
