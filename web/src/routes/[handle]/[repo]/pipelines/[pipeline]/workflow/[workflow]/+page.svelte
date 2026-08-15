<script lang="ts">
	import TriangleAlert from "$icon/triangle-alert";
	import PipelineCardContent from "$lib/components/repo/pipelines/PipelineCardContent.svelte";
	import WorkflowLogs from "$lib/components/repo/pipelines/WorkflowLogs.svelte";
	import WorkflowSidebar from "$lib/components/repo/pipelines/WorkflowSidebar.svelte";
	import { errorDetails, errorMessage, isLive } from "$lib/components/repo/pipelines/pipeline";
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

<TabPanel padded={false} class="p-4">
	<PipelineCardContent
		ownerHandle={data.repo.ownerHandle}
		repoName={data.repo.name}
		pipeline={data.pipeline}
	/>
</TabPanel>

<div class="mt-2 grid grid-cols-1 gap-3 lg:grid-cols-[240px_minmax(0,1fr)]">
	<div class="min-w-0">
		<WorkflowSidebar
			ownerHandle={data.repo.ownerHandle}
			repoName={data.repo.name}
			pipelineId={data.pipeline.id}
			workflows={data.pipeline.workflows}
			active={data.workflow.name}
			createdAt={data.pipeline.createdAt}
		/>
	</div>
	<div class="min-w-0">
		{#if data.workflow.error}
			<div
				class="mb-3 flex items-start gap-2 rounded border border-border-danger bg-background-danger-subtle p-3 text-foreground-danger"
			>
				<TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
				<div class="min-w-0 flex-1">
					<div class="break-words whitespace-pre-wrap">
						{errorMessage(data.workflow.error)}
					</div>
					{#if errorDetails(data.workflow.error)}
						<div class="typography-monospace-small break-words whitespace-pre-wrap">
							{errorDetails(data.workflow.error)}
						</div>
					{/if}
				</div>
			</div>
		{/if}
		<WorkflowLogs steps={stream.steps} status={stream.status} error={stream.error} />
	</div>
</div>
