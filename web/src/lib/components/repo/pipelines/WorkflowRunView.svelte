<script lang="ts">
	import type { PipelineSummary, WorkflowSummary } from "$lib/components/repo/types";
	import PipelineCardContent from "$lib/components/repo/pipelines/PipelineCardContent.svelte";
	import WorkflowView from "$lib/components/repo/pipelines/WorkflowView.svelte";
	import { isLive } from "$lib/components/repo/pipelines/pipeline";
	import { LogStream } from "$lib/components/repo/pipelines/logStream.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import { createSpindleClient, getPipeline, toPipelineSummary } from "$lib/api/spindle";
	import { pollPipelineCollection } from "$lib/components/repo/pipelines/livePipelines";
	import { untrack } from "svelte";

	// the log stream's effects need a sync context, so the page awaits before rendering this
	interface Props {
		ownerHandle: string;
		repoName: string;
		spindle: string;
		repoDid: string;
		pipeline: PipelineSummary;
		workflow: WorkflowSummary;
	}

	let { ownerHandle, repoName, spindle, repoDid, pipeline, workflow }: Props = $props();

	let currentPipeline = $state.raw(untrack(() => pipeline));
	const currentWorkflow = $derived(
		currentPipeline.workflows.find((candidate) => candidate.name === workflow.name) ?? workflow
	);

	$effect(() => {
		currentPipeline = pipeline;
		const ctx = createSpindleClient(spindle, fetch);
		return pollPipelineCollection(
			[pipeline],
			async (_pipelines, signal) => {
				const result = await getPipeline(ctx, { pipeline: pipeline.id }, { signal });
				if (result.repo !== repoDid) throw new Error("pipeline belongs to another repo");
				return [{ ...pipeline, workflows: toPipelineSummary(result, repoDid).workflows }];
			},
			(updated) => ([currentPipeline] = updated)
		);
	});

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
	<PipelineCardContent {ownerHandle} {repoName} pipeline={currentPipeline} link={true} />
</TabPanel>

<div class="mt-2">
	<!-- the log view carries per-run state — what the reader folded, which steps it has
	     already seen settle, whether the run was live when it opened — and step ids
	     repeat across workflows, so switching workflow has to hand it a clean slate -->
	{#key workflow.name}
		<WorkflowView
			{ownerHandle}
			{repoName}
			pipeline={currentPipeline}
			workflow={currentWorkflow}
			steps={stream.steps}
			status={stream.status}
			error={stream.error}
		/>
	{/key}
</div>
