<script module lang="ts">
	import { routePath } from "$lib/routes";
	import { tv } from "tailwind-variants";

	export const workflowSidebar = tv({
		slots: {
			list: "flex flex-col gap-2",
			card: "flex flex-col gap-1.5 rounded border px-3 py-2.5 transition-colors",
			top: "flex items-center justify-between gap-3",
			link: "flex min-w-0 items-center gap-0.5 no-underline hover:no-underline",
			name: "truncate font-medium text-foreground-default",
			arrow: "size-4 shrink-0 text-foreground-default",
			age: "shrink-0 text-foreground-muted",
			bottom: "flex items-center justify-between gap-2",
			status: "flex min-w-0 items-center gap-1.5",
			label: "truncate font-semibold text-foreground-default",
			duration: "shrink-0 text-foreground-muted tabular-nums"
		},
		variants: {
			active: {
				true: { card: "border-transparent bg-background-inset" },
				false: { card: "border-border-default bg-background-default" }
			}
		},
		defaultVariants: { active: false }
	});
</script>

<script lang="ts">
	import ArrowUpRight from "$icon/arrow-up-right";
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
	}

	let { ownerHandle, repoName, pipelineId, workflows, active, createdAt }: Props = $props();

	const classes = workflowSidebar;

	// preserve order returned by spindle
	const href = (name: string) =>
		routePath(
			`/${ownerHandle}/${repoName}/pipelines/${pipelineId}/workflow/${encodeURIComponent(name)}`
		);
</script>

<div class={classes().list()}>
	{#each workflows as workflow (workflow.name)}
		{@const slots = classes({ active: workflow.name === active })}
		<div class={slots.card()}>
			<div class={slots.top()}>
				<a href={href(workflow.name)} class={slots.link()}>
					<span class={slots.name()} title={workflow.name}>{workflow.name}</span>
					<ArrowUpRight class={slots.arrow()} aria-hidden="true" />
				</a>
				<TimeAgo
					value={workflow.startedAt ?? workflow.finishedAt ?? createdAt}
					class={slots.age()}
				/>
			</div>
			<div class={slots.bottom()}>
				<div class={slots.status()}>
					<PipelineStatusIcon status={workflow.status} colored class="size-4" />
					<span class={slots.label()}>{STATUS_LABELS[workflow.status]}</span>
				</div>
				{#if workflow.duration > 0}
					<span class={slots.duration()}>{formatDuration(workflow.duration)}</span>
				{/if}
			</div>
		</div>
	{/each}
</div>
