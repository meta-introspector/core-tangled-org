<script lang="ts">
	import TriangleAlert from "$icon/triangle-alert";
	import type { PipelineSummary, WorkflowSummary } from "#lib/components/repo/types.ts";
	import WorkflowLogs from "#lib/components/repo/pipelines/WorkflowLogs.svelte";
	import WorkflowSidebar from "#lib/components/repo/pipelines/WorkflowSidebar.svelte";
	import WorkflowSteps from "#lib/components/repo/pipelines/WorkflowSteps.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { errorDetails, errorMessage } from "#lib/components/repo/pipelines/pipeline.ts";
	import { sentence } from "#lib/format.ts";
	import type { LogStep } from "#lib/components/repo/pipelines/logs.ts";
	import type { LogStreamStatus } from "#lib/components/repo/pipelines/logStream.svelte.ts";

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

	let visibleStep = $state<number | undefined>(undefined);
	let scrollToStep = $state<((id: number) => void) | undefined>(undefined);
</script>

{#snippet stepRail()}
	<WorkflowSteps
		{steps}
		workflowStatus={workflow.status}
		current={visibleStep}
		onselect={(id) => scrollToStep?.(id)}
	/>
{/snippet}

<div class="grid grid-cols-1 gap-sm lg:grid-cols-[240px_minmax(0,1fr)] lg:gap-xs">
	<div class="min-w-0">
		<WorkflowSidebar
			{ownerHandle}
			{repoName}
			pipelineId={pipeline.id}
			workflows={pipeline.workflows}
			active={workflow.name}
			createdAt={pipeline.createdAt}
			activeExtra={steps.length > 0 ? stepRail : undefined}
		/>
	</div>
	<!-- stacked on mobile, the workflow list and the run's steps are both lists of bordered
	     rows and read as one; the rule splits them, the side-by-side layout doesn't need it -->
	<Separator class="lg:hidden" />
	<div class="flex min-w-0 flex-col">
		{#if workflow.error}
			<!-- same danger surface as the Error component -->
			<div
				class="mb-xs flex items-start gap-xs overflow-hidden rounded-md border border-border-danger bg-background-danger-subtle px-sm py-xs text-foreground-danger dark:border-border-danger/60 dark:bg-background-danger-subtle/20"
			>
				<TriangleAlert class="mt-3xs size-3.5 shrink-0" aria-hidden="true" />
				<div class="min-w-0 flex-1">
					<div class="wrap-break-word whitespace-pre-wrap">
						{sentence(errorMessage(workflow.error))}
					</div>
					{#if errorDetails(workflow.error)}
						<div class="typography-monospace-small wrap-break-word whitespace-pre-wrap">
							{errorDetails(workflow.error)}
						</div>
					{/if}
				</div>
			</div>
		{/if}
		<!-- the log view carries per-run state — what the reader folded, which steps it has
		     already seen settle, whether the run was live when it opened — and step ids
		     repeat across workflows, so switching workflow has to hand it a clean slate -->
		{#key workflow.name}
			<WorkflowLogs
				{steps}
				{status}
				workflowStatus={workflow.status}
				{error}
				onready={(jump) => (scrollToStep = jump)}
				onvisiblestep={(id) => (visibleStep = id)}
			/>
		{/key}
	</div>
</div>
