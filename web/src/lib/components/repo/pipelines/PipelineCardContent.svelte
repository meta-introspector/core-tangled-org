<script lang="ts">
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import { longSummary } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineCommit from "#lib/components/repo/pipelines/PipelineCommit.svelte";
	import PipelineTiming from "#lib/components/repo/pipelines/PipelineTiming.svelte";
	import PipelineTrigger from "#lib/components/repo/pipelines/PipelineTrigger.svelte";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		/** fork repo did -> `owner/name`, streams in behind the list */
		forkLabels?: Record<string, string> | Promise<Record<string, string>>;
	}

	let { ownerHandle, repoName, pipeline, forkLabels }: Props = $props();
</script>

<div class="flex min-w-0 items-center justify-between gap-sm pb-xs md:pb-none">
	<div class="flex min-w-0 flex-wrap items-center gap-x-xs gap-y-2xs">
		<PipelineTrigger {ownerHandle} {repoName} {pipeline} {forkLabels} />
	</div>

	<div class="flex shrink-0 items-center gap-xs">
		<PipelineCommit {ownerHandle} {repoName} {pipeline} />
	</div>
</div>

<div class="flex flex-wrap items-center justify-between gap-x-sm text-foreground-muted">
	<span class="flex flex-wrap items-center gap-sm">
		<span title={longSummary(pipeline) || undefined}>
			<PipelineWorkflows {ownerHandle} {repoName} {pipeline} />
		</span>
	</span>

	<span class="flex flex-wrap items-center gap-sm md:mr-1.5">
		<PipelineTiming {pipeline} />
	</span>
</div>
