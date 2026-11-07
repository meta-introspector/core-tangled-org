<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const workflowSidebar = tv({
		slots: {
			list: "flex flex-col divide-y divide-border-default overflow-hidden rounded-md border border-border-default bg-background-subtle dark:divide-border-disabled dark:bg-background-default",
			// a click anywhere on the card follows the workflow name, its one link
			card: "flex flex-col gap-1.5 px-sm py-2.5 hover:bg-background-default dark:hover:bg-background-subtle",
			// the step rows are buttons, and a button can't nest inside the card element
			// itself, so the active card's chrome moves to this wrapper and the header
			// shrinks down to just its own area
			wrapper: "bg-background-default dark:bg-background-subtle",
			header: "flex w-full cursor-pointer flex-col gap-1.5 px-sm py-2.5 text-left select-none",
			divider: "border-t border-border-default dark:border-border-disabled",
			top: "flex items-center justify-between gap-sm",
			name: "truncate font-medium text-foreground-default",
			age: "shrink-0 text-foreground-muted",
			bottom: "flex items-center justify-between gap-xs",
			status: "flex min-w-0 items-center gap-1.5",
			label: "truncate font-semibold text-foreground-default",
			duration: "shrink-0 text-foreground-muted tabular-nums",
			extra: "min-w-0 bg-background-subtle p-2xs dark:bg-background-default"
		}
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import { navigating, page } from "$app/state";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { formatDuration } from "#lib/format.ts";
	import type { WorkflowSummary } from "#lib/components/repo/types.ts";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "#lib/motion/spring.ts";
	import { isLive, STATUS_LABELS } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineStatusIcon from "#lib/components/repo/pipelines/PipelineStatusIcon.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipelineId: string;
		workflows: WorkflowSummary[];
		/** the workflow whose logs are on screen */
		active: string;
		/** falls back to the run's own stamp for a workflow the spindle hasn't started */
		createdAt: string;
		activeExtra?: Snippet;
	}

	let { ownerHandle, repoName, pipelineId, workflows, active, createdAt, activeExtra }: Props =
		$props();

	const classes = workflowSidebar;

	// preserve order returned by spindle
	const href = (name: string) =>
		resolve(
			`/${ownerHandle}/${repoName}/pipelines/${pipelineId}/workflow/${encodeURIComponent(name)}` as "/"
		);

	const railId = $props.id();

	const target = $derived(navigating.to?.params?.workflow ?? page.params.workflow ?? active);

	let choice = $state<{ name: string; open: boolean } | null>(null);

	const expanded = $derived.by(() => {
		if (choice?.name === target) return choice.open;
		const current = workflows.find((workflow) => workflow.name === target);
		return current !== undefined && isLive(current.status);
	});

	const toggle = () => (choice = { name: target, open: !expanded });
</script>

{#snippet cardBody(workflow: WorkflowSummary, link: boolean)}
	<div class={classes().top()}>
		{#if link}
			<RowLink href={href(workflow.name)} class={classes().name()} title={workflow.name}
				>{workflow.name}</RowLink
			>
		{:else}
			<span class={classes().name()} title={workflow.name}>{workflow.name}</span>
		{/if}
		<TimeAgo
			value={workflow.startedAt ?? workflow.finishedAt ?? createdAt}
			class={classes().age()}
		/>
	</div>
	<div class={classes().bottom()}>
		<div class={classes().status()}>
			<PipelineStatusIcon status={workflow.status} colored />
			<span class={classes().label()}>{STATUS_LABELS[workflow.status]}</span>
		</div>
		{#if workflow.duration > 0}
			<span class={classes().duration()}>{formatDuration(workflow.duration)}</span>
		{/if}
	</div>
{/snippet}

<div class={classes().list()}>
	{#each workflows as workflow (workflow.name)}
		{#if workflow.name === target}
			<div class={classes().wrapper()}>
				<button
					type="button"
					class={classes().header()}
					aria-expanded={expanded}
					aria-controls={railId}
					onclick={toggle}
				>
					{@render cardBody(workflow, false)}
				</button>
				{#if workflow.name === active && activeExtra}
					<div
						id={railId}
						class="rail"
						class:open={expanded}
						style:--rail-duration="{CROSSFADE_DURATION}ms"
						style:--rail-easing={CROSSFADE_EASING}
					>
						<div class="min-h-0 overflow-hidden" inert={!expanded}>
							<div class={classes().divider()}></div>
							<div class={classes().extra()}>{@render activeExtra()}</div>
						</div>
					</div>
				{/if}
			</div>
		{:else}
			<div class={clickableRow({ hover: "none", class: classes().card() })} {@attach rowLink}>
				{@render cardBody(workflow, true)}
			</div>
		{/if}
	{/each}
</div>

<style>
	.rail {
		display: grid;
		grid-template-rows: 0fr;
		transition: grid-template-rows var(--rail-duration) var(--rail-easing);
	}

	.rail.open {
		grid-template-rows: 1fr;
	}

	@media (prefers-reduced-motion: reduce) {
		.rail {
			transition: none;
		}
	}
</style>
