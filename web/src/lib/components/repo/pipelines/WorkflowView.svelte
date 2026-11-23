<script lang="ts">
	import ListTree from "$icon/list-tree";
	import PanelLeftClose from "$icon/panel-left-close";
	import PanelLeftOpen from "$icon/panel-left-open";
	import TriangleAlert from "$icon/triangle-alert";
	import { prefersReducedMotion } from "svelte/motion";
	import type { PipelineSummary, WorkflowSummary } from "#lib/components/repo/types.ts";
	import WorkflowLogs from "#lib/components/repo/pipelines/WorkflowLogs.svelte";
	import WorkflowSidebar from "#lib/components/repo/pipelines/WorkflowSidebar.svelte";
	import WorkflowSteps from "#lib/components/repo/pipelines/WorkflowSteps.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import { errorDetails, errorMessage } from "#lib/components/repo/pipelines/pipeline.ts";
	import { RAIL_DURATION, railEasing } from "#lib/motion/spring.ts";
	import { revealWidth } from "#lib/motion/reveal.ts";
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

	let listOpen = $state(true);
	let listSheetOpen = $state(false);
</script>

{#snippet stepRail()}
	<WorkflowSteps
		{steps}
		workflowStatus={workflow.status}
		current={visibleStep}
		onselect={(id) => {
			scrollToStep?.(id);
			listSheetOpen = false;
		}}
	/>
{/snippet}

{#snippet workflowList(onselect?: () => void)}
	<WorkflowSidebar
		{ownerHandle}
		{repoName}
		pipelineId={pipeline.id}
		workflows={pipeline.workflows}
		active={workflow.name}
		createdAt={pipeline.createdAt}
		activeExtra={steps.length > 0 ? stepRail : undefined}
		{onselect}
	/>
{/snippet}

<Card padding="none" class="flex min-h-0 grow flex-col">
	<div class="flex min-h-12 shrink-0 items-center gap-xs border-b border-border-default px-sm">
		<Button
			variant="ghost"
			size="small"
			icon={listOpen ? PanelLeftClose : PanelLeftOpen}
			title={listOpen ? "Hide workflows" : "Show workflows"}
			class="max-sm:hidden"
			onclick={() => (listOpen = !listOpen)}
		/>
		<Button
			variant="ghost"
			size="small"
			icon={ListTree}
			class="sm:hidden"
			onclick={() => (listSheetOpen = true)}
		>
			Workflows
		</Button>
		<span class="min-w-0 truncate font-medium text-foreground-default">{workflow.name}</span>
	</div>
	<div class="flex min-h-0 grow">
		{#if listOpen}
			<div
				class="hidden min-h-0 shrink-0 sm:flex"
				transition:revealWidth={{
					duration: prefersReducedMotion.current ? 0 : RAIL_DURATION,
					easing: railEasing
				}}
			>
				<aside
					class="flex min-h-0 w-60 shrink-0 flex-col border-r border-border-default bg-background-subtle dark:bg-background-default"
				>
					<div class="min-h-0 grow overflow-y-auto">
						{@render workflowList()}
					</div>
				</aside>
			</div>
		{/if}
		<div class="flex min-h-0 min-w-0 flex-1 flex-col">
			{#if workflow.error}
				<!-- its own row above the log, with the rule under it as the separator -->
				<div
					class="flex shrink-0 items-start gap-xs border-b border-border-default bg-background-danger-subtle px-sm py-xs text-foreground-danger dark:bg-background-danger-subtle/20"
				>
					<TriangleAlert class="mt-3xs size-3.5 shrink-0" aria-hidden="true" />
					<div class="min-w-0 flex-1">
						<div class="wrap-break-word whitespace-pre-wrap">
							{sentence(errorMessage(workflow.error))}
						</div>
						{#if errorDetails(workflow.error)}
							<div
								class="typography-monospace-small wrap-break-word whitespace-pre-wrap"
							>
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
</Card>

<Modal drawer title="Workflows" bind:open={listSheetOpen}>
	{@render workflowList(() => (listSheetOpen = false))}
</Modal>
