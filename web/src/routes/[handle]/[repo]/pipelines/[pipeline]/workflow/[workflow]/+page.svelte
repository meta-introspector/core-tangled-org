<script lang="ts">
	import PipelineCardContent from "$lib/components/repo/pipelines/PipelineCardContent.svelte";
	import WorkflowView from "$lib/components/repo/pipelines/WorkflowView.svelte";
	import { isLive } from "$lib/components/repo/pipelines/pipeline";
	import { LogStream } from "$lib/components/repo/pipelines/logStream.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();

	const stream = $derived(
		new LogStream({
			host: data.spindle,
			pipeline: data.pipeline.id,
			workflow: data.workflow.name,
			live: isLive(data.workflow.status)
		})
	);

	$effect(() => {
		const current = stream;
		current.open();
		return () => current.destroy();
	});
</script>

<svelte:head>
	<title>{data.workflow.name} · Pipeline {data.pipeline.id} · Tangled</title>
</svelte:head>

<TabPanel padded={false} class="flex flex-col gap-2 p-4">
	<PipelineCardContent
		ownerHandle={data.repo.ownerHandle}
		repoName={data.repo.name}
		pipeline={data.pipeline}
		link={true}
	/>
</TabPanel>

<div class="mt-2">
	<WorkflowView
		ownerHandle={data.repo.ownerHandle}
		repoName={data.repo.name}
		pipeline={data.pipeline}
		workflow={data.workflow}
		steps={stream.steps}
		status={stream.status}
		error={stream.error}
	/>
</div>
