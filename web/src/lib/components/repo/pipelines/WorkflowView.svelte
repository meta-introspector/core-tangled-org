<script lang="ts">
	import TriangleAlert from "$icon/triangle-alert";
	import type { PipelineSummary, WorkflowSummary } from "$lib/components/repo/types";
	import WorkflowLogs from "./WorkflowLogs.svelte";
	import WorkflowSidebar from "./WorkflowSidebar.svelte";
	import { errorDetails, errorMessage, isLive } from "./pipeline";
	import type { LogStep } from "./logs";
	import type { LogStreamStatus } from "./logStream.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
		/** the workflow whose logs are on screen */
		workflow: WorkflowSummary;
		steps: LogStep[];
		status: LogStreamStatus;
		/** stream error frame if the spindle sent one */
		error?: string | null;
	}

	let {
		ownerHandle,
		repoName,
		pipeline,
		workflow,
		steps,
		status,
		error = null
	}: Props = $props();

	const live = $derived(isLive(workflow.status));
</script>

<div class="grid grid-cols-1 gap-2 lg:grid-cols-[240px_minmax(0,1fr)]">
	<div class="min-w-0">
		<WorkflowSidebar
			{ownerHandle}
			{repoName}
			pipelineId={pipeline.id}
			workflows={pipeline.workflows}
			active={workflow.name}
			createdAt={pipeline.createdAt}
		/>
	</div>
	<div class="min-w-0">
		{#if workflow.error}
			<!-- same danger surface as the Error component -->
			<div
				class="mb-2 flex items-start gap-2 overflow-hidden rounded-sm border border-border-danger bg-background-danger-subtle px-3 py-2 text-foreground-danger dark:border-border-danger/60 dark:bg-background-danger-subtle/20"
			>
				<TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
				<div class="min-w-0 flex-1">
					<div class="wrap-break-word whitespace-pre-wrap">
						{errorMessage(workflow.error)}
					</div>
					{#if errorDetails(workflow.error)}
						<div class="typography-monospace-small wrap-break-word whitespace-pre-wrap">
							{errorDetails(workflow.error)}
						</div>
					{/if}
				</div>
			</div>
		{/if}
		<WorkflowLogs {steps} {status} {live} {error} />
	</div>
</div>
