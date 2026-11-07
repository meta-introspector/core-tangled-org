<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const workflowSteps = tv({
		slots: {
			list: "flex flex-col",
			row: "flex h-9 items-center gap-2.5 rounded-md px-xs text-left",
			name: "min-w-0 flex-1 truncate",
			duration:
				"shrink-0 typography-monospace-regular font-normal text-foreground-muted tabular-nums transition-opacity duration-150 motion-reduce:transition-none"
		},
		variants: {
			interactive: {
				true: {
					row: "w-full cursor-pointer select-none hover:bg-background-inset dark:hover:bg-background-subtle"
				},
				false: {}
			},
			status: {
				pending: { name: "text-foreground-subtle" },
				active: { name: "font-medium text-foreground-default" },
				done: { name: "text-foreground-default" },
				error: { name: "font-medium text-foreground-danger" }
			},
			revealed: {
				true: { duration: "" },
				false: { duration: "opacity-0" }
			}
		},
		defaultVariants: { interactive: false }
	});
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import type { PipelineStatus } from "#lib/components/repo/types.ts";
	import { formatDuration } from "#lib/format.ts";
	import ShimmerText from "#lib/components/ui/ShimmerText.svelte";
	import StepStatusIcon from "#lib/components/repo/pipelines/StepStatusIcon.svelte";
	import { isLive } from "#lib/components/repo/pipelines/pipeline.ts";
	import { narrate, stepStatuses, type LogStep } from "#lib/components/repo/pipelines/logs.ts";

	interface Props {
		steps: LogStep[];
		workflowStatus: PipelineStatus;
		current?: number;
		onselect?: (id: number) => void;
		ariaLabel?: string;
	}

	let {
		steps,
		workflowStatus,
		current,
		onselect,
		ariaLabel = "Workflow steps"
	}: Props = $props();

	const classes = workflowSteps;
	const statuses = $derived(stepStatuses(steps, workflowStatus));

	const animate = untrack(() => isLive(workflowStatus));

	const rows = $derived(
		steps.map((step, i) => ({
			id: step.id,
			name: step.name,
			status: statuses[i],
			duration:
				step.finishedAt !== undefined
					? formatDuration(step.finishedAt - step.startedAt)
					: ""
		}))
	);

	const message = $derived(narrate(steps, workflowStatus));
	let spoken = $state("");
	$effect(() => {
		const next = message;
		const timer = setTimeout(() => (spoken = next), 500);
		return () => clearTimeout(timer);
	});
</script>

{#if steps.length > 0}
	<ol class={classes().list()} aria-label={ariaLabel}>
		{#each rows as row (row.id)}
			{@const revealed = row.duration !== ""}
			{@const slots = classes({
				interactive: Boolean(onselect),
				status: row.status,
				revealed
			})}
			{#snippet content()}
				<StepStatusIcon status={row.status} {animate} class="shrink-0" />
				<span class={slots.name()}>
					{#if row.status === "active"}
						<ShimmerText color="inherit">{row.name}</ShimmerText>
					{:else}
						{row.name}
					{/if}
				</span>
				<span class={slots.duration()} aria-hidden={revealed ? undefined : "true"}>
					{row.duration}
				</span>
			{/snippet}
			<li>
				{#if onselect}
					<button
						type="button"
						class={slots.row()}
						aria-current={current === row.id ? "step" : undefined}
						onclick={() => onselect(row.id)}
					>
						{@render content()}
					</button>
				{:else}
					<div class={slots.row()} aria-current={current === row.id ? "step" : undefined}>
						{@render content()}
					</div>
				{/if}
			</li>
		{/each}
	</ol>
{/if}

<!-- outside the list on purpose: a live region inserted in the same paint as its first
     text is read by nothing, so it has to already be there when the sentence lands -->
<span role="status" class="sr-only">{spoken}</span>
