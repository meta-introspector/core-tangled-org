<script lang="ts">
	import type { PipelineSummary, WorkflowSummary } from "#lib/components/repo/types.ts";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import PipelineRetryButton from "#lib/components/repo/pipelines/PipelineRetryButton.svelte";
	import WorkflowView from "#lib/components/repo/pipelines/WorkflowView.svelte";
	import {
		isFinished,
		isLive,
		isWorkflowFinished
	} from "#lib/components/repo/pipelines/pipeline.ts";
	import { LogStream } from "#lib/components/repo/pipelines/logStream.svelte.ts";
	import {
		getPipeline,
		spindleReader,
		spindleReadToken,
		toPipelineSummary
	} from "#lib/api/spindle.ts";
	import { nsidOf } from "#lib/api/syntax.ts";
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
		access?: { knot?: string; private: boolean };
		/** resolves to the new run's id */
		retry?: (workflowName?: string) => Promise<string>;
	}

	let {
		ownerHandle,
		repoName,
		spindle,
		repoDid,
		pipeline,
		workflow,
		access = { private: false },
		retry
	}: Props = $props();

	const LOGS_NSID = nsidOf("org.tangled.ci.subscribePipelineLogs");

	let currentPipeline = $state.raw(untrack(() => pipeline));
	const currentWorkflow = $derived(
		currentPipeline.workflows.find((candidate) => candidate.name === workflow.name) ?? workflow
	);
	const pipelineFinished = $derived(isFinished(currentPipeline));

	$effect(() => {
		currentPipeline = pipeline;
		const repo = { ...access, repoDid };
		let reader: ReturnType<typeof spindleReader> | undefined;
		return pollPipelineCollection(
			[pipeline],
			async (_pipelines, signal) => {
				const ctx = await (reader ??= spindleReader(spindle, repo, fetch));
				if (!ctx) throw new Error("only the browser reads this spindle");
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
			settled: () => !isLive(currentWorkflow.status),
			token: () => spindleReadToken(spindle, { ...access, repoDid }, LOGS_NSID)
		})
	);

	const retryToNewRun = async (onlyWorkflow?: string) => {
		if (!retry) return;
		const workflowName = onlyWorkflow ?? workflow.name;
		const id = await retry(onlyWorkflow);
		await goto(
			resolve(
				`/${ownerHandle}/${repoName}/pipelines/${id}/workflow/${encodeURIComponent(workflowName)}` as "/"
			)
		);
	};

	$effect(() => {
		const current = stream;
		current.open();
		return () => current.destroy();
	});
</script>

<WorkflowView
	dock
	{ownerHandle}
	{repoName}
	pipeline={currentPipeline}
	workflow={currentWorkflow}
	steps={stream.steps}
	status={stream.status}
	error={stream.error}
>
	{#snippet actions()}
		{#if retry && isWorkflowFinished(currentWorkflow.status)}
			<PipelineRetryButton
				workflowName={currentWorkflow.name}
				pipelineDisabled={!pipelineFinished}
				retry={retryToNewRun}
			/>
		{/if}
	{/snippet}
</WorkflowView>
