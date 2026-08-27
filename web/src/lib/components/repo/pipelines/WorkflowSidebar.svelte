<script module lang="ts">
	import { tv } from "tailwind-variants";

	// the chrome that says "this is the workflow you are looking at", worn either by the
	// card itself or, once the card has a step rail nested in it, by the wrapper
	const ACTIVE_CHROME = "border-border-disabled bg-background-default dark:bg-background-subtle";

	export const workflowSidebar = tv({
		slots: {
			list: "flex flex-col gap-2",
			// the whole card is the link to the workflow
			card: "flex flex-col gap-1.5 rounded-sm border px-3 py-2.5 no-underline transition-colors hover:no-underline",
			// the step rows are buttons, and a button can't nest inside the <a> that used
			// to be the whole card, so the active card's chrome moves to this wrapper and
			// the <a> shrinks down to just its header area
			wrapper: `overflow-hidden rounded-sm border ${ACTIVE_CHROME}`,
			link: "flex flex-col gap-1.5 px-3 py-2.5 no-underline transition-colors hover:no-underline",
			divider: "border-t border-border-default dark:border-border-disabled",
			top: "flex items-center justify-between gap-3",
			name: "truncate font-medium text-foreground-default",
			age: "shrink-0 text-foreground-muted",
			bottom: "flex items-center justify-between gap-2",
			status: "flex min-w-0 items-center gap-1.5",
			label: "truncate font-semibold text-foreground-default",
			duration: "shrink-0 text-foreground-muted tabular-nums",
			// recessed a step below the card's own surface, and inverted the same way the
			// card's own background does between themes, so it reads as sunken in both
			extra: "min-w-0 bg-background-subtle p-1 dark:bg-background-default"
		},
		variants: {
			active: {
				true: { card: ACTIVE_CHROME },
				false: {
					card: "border-border-default bg-background-subtle hover:border-border-disabled hover:bg-background-default dark:bg-background-default dark:hover:bg-background-subtle"
				}
			}
		},
		defaultVariants: { active: false }
	});
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import { formatDuration } from "$lib/format";
	import type { WorkflowSummary } from "$lib/components/repo/types";
	import { STATUS_LABELS } from "./pipeline";
	import PipelineStatusIcon from "./PipelineStatusIcon.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipelineId: string;
		workflows: WorkflowSummary[];
		/** the workflow whose logs are on screen */
		active: string;
		/** falls back to the run's own stamp for a workflow the spindle hasn't started */
		createdAt: string;
		/** rendered right under the active workflow's card */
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
</script>

{#snippet cardBody(workflow: WorkflowSummary)}
	<div class={classes().top()}>
		<span class={classes().name()} title={workflow.name}>{workflow.name}</span>
		<TimeAgo
			value={workflow.startedAt ?? workflow.finishedAt ?? createdAt}
			class={classes().age()}
		/>
	</div>
	<div class={classes().bottom()}>
		<div class={classes().status()}>
			<PipelineStatusIcon status={workflow.status} colored class="size-4" />
			<span class={classes().label()}>{STATUS_LABELS[workflow.status]}</span>
		</div>
		{#if workflow.duration > 0}
			<span class={classes().duration()}>{formatDuration(workflow.duration)}</span>
		{/if}
	</div>
{/snippet}

<div class={classes().list()}>
	{#each workflows as workflow (workflow.name)}
		{#if workflow.name === active && activeExtra}
			<div class={classes().wrapper()}>
				<a href={href(workflow.name)} class={classes().link()} aria-current="page">
					{@render cardBody(workflow)}
				</a>
				<div class={classes().divider()}></div>
				<div class={classes().extra()}>{@render activeExtra()}</div>
			</div>
		{:else}
			{@const slots = classes({ active: workflow.name === active })}
			<a
				href={href(workflow.name)}
				class={slots.card()}
				aria-current={workflow.name === active ? "page" : undefined}
			>
				{@render cardBody(workflow)}
			</a>
		{/if}
	{/each}
</div>
