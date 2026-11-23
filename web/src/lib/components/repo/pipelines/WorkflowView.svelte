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
	import Separator from "#lib/components/ui/Separator.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import {
		errorDetails,
		errorMessage,
		longSummary
	} from "#lib/components/repo/pipelines/pipeline.ts";
	import { fade } from "svelte/transition";
	import {
		CROSSFADE_DURATION,
		RAIL_DURATION,
		crossfadeEasing,
		railEasing
	} from "#lib/motion/spring.ts";
	import { revealWidth } from "#lib/motion/reveal.ts";
	import { sentence } from "#lib/format.ts";
	import { cn } from "tailwind-variants";
	import { PageDock } from "#lib/pageDock.svelte.ts";
	import PipelineCommit from "#lib/components/repo/pipelines/PipelineCommit.svelte";
	import PipelineTiming from "#lib/components/repo/pipelines/PipelineTiming.svelte";
	import PipelineTrigger from "#lib/components/repo/pipelines/PipelineTrigger.svelte";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import type { Snippet } from "svelte";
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
		dock?: boolean;
		actions?: Snippet;
	}

	let {
		ownerHandle,
		repoName,
		pipeline,
		workflow,
		steps,
		status,
		error = null,
		dock = false,
		actions
	}: Props = $props();

	let visibleStep = $state<number | undefined>(undefined);
	let scrollToStep = $state<((id: number) => void) | undefined>(undefined);

	const pageDock = new PageDock();
	let logScroll = $state(0);

	let listOpen = $state(true);
	const nameFade = $derived({
		duration: prefersReducedMotion.current ? 0 : CROSSFADE_DURATION,
		easing: crossfadeEasing
	});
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

{#snippet workflowList(onselect?: () => void, sheet = false)}
	<WorkflowSidebar
		{ownerHandle}
		{repoName}
		pipelineId={pipeline.id}
		workflows={pipeline.workflows}
		active={workflow.name}
		createdAt={pipeline.createdAt}
		activeExtra={steps.length > 0 ? stepRail : undefined}
		{onselect}
		{sheet}
	/>
{/snippet}

<div class={cn("flex min-h-0 grow flex-col", dock && "shrink-0")} {@attach dock && pageDock.attach}>
	<Card
		padding="none"
		rounded={!(dock && pageDock.flush)}
		class={cn("flex min-h-0 grow flex-col", dock && "sticky top-0 h-dvh shrink-0")}
	>
		<div
			class="flex shrink-0 flex-col gap-sm border-b border-border-default p-sm sm:min-h-12 sm:flex-row sm:items-center sm:py-xs"
		>
			<div class="flex min-w-0 items-start gap-sm sm:items-center">
				<Button
					variant="ghost"
					size="small"
					icon={listOpen ? PanelLeftClose : PanelLeftOpen}
					title={listOpen ? "Hide workflows" : "Show workflows"}
					class="shrink-0 max-sm:hidden"
					onclick={() => (listOpen = !listOpen)}
				/>
				<div class="flex min-w-0 flex-wrap items-center gap-x-xs gap-y-2xs">
					<PipelineTrigger {ownerHandle} {repoName} {pipeline} />
					<PipelineCommit {ownerHandle} {repoName} {pipeline} />
				</div>
				{#if !listOpen}
					<span
						class="shrink-0 text-foreground-subtle max-sm:hidden"
						aria-hidden="true"
						in:fade={nameFade}
					>
						<Separator variant="dot" />
					</span>
					<span
						class="min-w-0 truncate font-medium text-foreground-default max-sm:hidden"
						title={workflow.name}
						in:fade={nameFade}
					>
						{workflow.name}
					</span>
				{/if}
				<Button
					variant="ghost"
					icon={ListTree}
					class="-my-1.5 ml-auto shrink-0 sm:hidden"
					onclick={() => (listSheetOpen = true)}
				>
					Workflows
				</Button>
			</div>
			<div
				class="flex min-w-0 flex-wrap items-center gap-x-sm gap-y-xs sm:ml-auto sm:shrink-0"
			>
				<span
					class="min-w-0 flex-1 truncate font-medium text-foreground-default sm:hidden"
					title={workflow.name}
				>
					{workflow.name}
				</span>
				<div
					class="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-x-md gap-y-xs text-foreground-muted"
				>
					<span title={longSummary(pipeline) || undefined}>
						<PipelineWorkflows {ownerHandle} {repoName} {pipeline} plain />
					</span>
					<PipelineTiming {pipeline} />
					{@render actions?.()}
				</div>
			</div>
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
						dockTop={dock ? () => pageDock.top : undefined}
						onScrollExtent={(max) => (logScroll = max)}
						onready={(jump) => (scrollToStep = jump)}
						onvisiblestep={(id) => (visibleStep = id)}
					/>
				{/key}
			</div>
		</div>
	</Card>
	{#if dock}
		<div aria-hidden="true" class="shrink-0" style:height="{logScroll}px"></div>
	{/if}
</div>

<Modal drawer title="Workflows" bind:open={listSheetOpen}>
	{@render workflowList(() => (listSheetOpen = false), true)}
</Modal>
