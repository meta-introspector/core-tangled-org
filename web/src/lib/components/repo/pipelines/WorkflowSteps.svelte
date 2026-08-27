<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const workflowSteps = tv({
		slots: {
			list: "flex flex-col",
			row: "flex h-9 items-center gap-2.5 rounded-sm px-2 text-left",
			name: "min-w-0 flex-1 truncate",
			duration:
				"shrink-0 font-mono text-foreground-muted tabular-nums transition-opacity duration-150 motion-reduce:transition-none"
		},
		variants: {
			interactive: {
				true: {
					row: "w-full cursor-pointer hover:bg-background-inset dark:hover:bg-background-subtle"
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
	import type { PipelineStatus } from "$lib/components/repo/types";
	import { formatDuration } from "$lib/format";
	import ShimmerText from "$lib/components/ui/ShimmerText.svelte";
	import StepStatusIcon from "./StepStatusIcon.svelte";
	import { isLive } from "./pipeline";
	import { narrate, stepStatuses, type LogStep } from "./logs";

	interface Props {
		steps: LogStep[];
		workflowStatus: PipelineStatus;
		/** the step the log viewport is currently showing, if any */
		current?: number;
		/** jump the log to a step */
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

	// a run that was already over when the rail appeared has no news to break: every
	// state was settled before we got here, so the ticks are simply there. a run we
	// joined mid-flight keeps them arriving one by one
	const animate = untrack(() => isLive(workflowStatus));

	// the accumulator fills steps in place, so a keyed each over the step objects
	// themselves never sees a step finish — the item reference never changes. these
	// rows are rebuilt on every publish, which is what makes the row re-render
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

	// a run can flip through several steps a second, so the live region is told about it
	// half a beat late rather than on every transition. going through a derived is what
	// keeps the wait finite: a busy step flushes a new `steps` every frame without
	// changing the sentence, and only a new sentence may restart the timer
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
				<!-- the span stays mounted before the step ends so it has something to fade in; aria-hidden keeps the empty value out of the accessibility tree -->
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
