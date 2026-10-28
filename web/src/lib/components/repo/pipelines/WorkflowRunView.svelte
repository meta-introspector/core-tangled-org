<script lang="ts">
	import type { PipelineSummary, WorkflowSummary } from "#lib/components/repo/types.ts";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import PipelineCardContent from "#lib/components/repo/pipelines/PipelineCardContent.svelte";
	import PipelineRetryButton from "#lib/components/repo/pipelines/PipelineRetryButton.svelte";
	import WorkflowView from "#lib/components/repo/pipelines/WorkflowView.svelte";
	import { isFinished, isLive } from "#lib/components/repo/pipelines/pipeline.ts";
	import { LogStream } from "#lib/components/repo/pipelines/logStream.svelte.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import { createSpindleClient, getPipeline, toPipelineSummary } from "#lib/api/spindle.ts";
	import { pollPipelineCollection } from "#lib/components/repo/pipelines/livePipelines.ts";
	import { untrack } from "svelte";
	import type { Did } from "@atcute/lexicons";

	// the log stream's effects need a sync context, so the page awaits before rendering this
	interface Props {
		ownerHandle: string;
		repoName: string;
		spindle: string;
		repoDid: string;
		pipeline: PipelineSummary;
		workflow: WorkflowSummary;
		/** resolves to the new run's id */
		retry?: () => Promise<string>;
	}

	let { ownerHandle, repoName, spindle, repoDid, pipeline, workflow, retry }: Props = $props();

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
				const result = await getPipeline(
					ctx,
					{ repo: repoDid as Did, pipeline: pipeline.id },
					{ signal }
				);
				if (result.repo !== repoDid) throw new Error("pipeline belongs to another repo");
				return [{ ...pipeline, workflows: toPipelineSummary(result, repoDid).workflows }];
			},
			(updated) => ([currentPipeline] = updated)
		);
	});

	const stream = $derived(
		new LogStream({
			host: spindle,
			repo: repoDid,
			pipeline: pipeline.id,
			workflow: workflow.name,
			live: isLive(workflow.status)
		})
	);

	const retryToNewRun = async () => {
		if (!retry) return;
		const id = await retry();
		await goto(
			resolve(
				`/${ownerHandle}/${repoName}/pipelines/${id}/workflow/${encodeURIComponent(workflow.name)}` as "/"
			)
		);
	};

	$effect(() => {
		const current = stream;
		current.open();
		return () => current.destroy();
	});
</script>

<Card padding="none" class="flex flex-col gap-xs p-md">
	<PipelineCardContent {ownerHandle} {repoName} pipeline={currentPipeline} link={true}>
		{#snippet actions()}
			{#if retry && isFinished(currentPipeline)}
				<PipelineRetryButton retry={retryToNewRun} />
			{/if}
		{/snippet}
	</PipelineCardContent>
</Card>

<div class="mt-xs">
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
