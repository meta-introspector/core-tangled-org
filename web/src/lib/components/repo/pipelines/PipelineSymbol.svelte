<script module lang="ts">
	import { tv } from "tailwind-variants";
	import type { PipelineStatus } from "$lib/components/repo/types";

	/** the ring reuses the icon colours, so a status reads the same either way */
	export const STATUS_STROKES = {
		pending: "stroke-foreground-placeholder",
		running: "stroke-foreground-warning",
		success: "stroke-foreground-success",
		failed: "stroke-foreground-danger",
		timeout: "stroke-foreground-warning",
		cancelled: "stroke-foreground-muted"
	} satisfies Record<PipelineStatus, string>;

	export const pipelineSymbol = tv({
		slots: {
			// the glyph that stands in when the ring would be one flat colour
			icon: "size-4 shrink-0",
			waiting: "size-4 shrink-0 text-foreground-muted",
			// -rotate-90 puts the first arc at twelve o'clock instead of three
			ring: "size-4 shrink-0 -rotate-90"
		}
	});

	const RADIUS = 8;
	const CIRCUMFERENCE = 2 * Math.PI * RADIUS;
</script>

<script lang="ts">
	import Hourglass from "$icon/hourglass";
	import type { PipelineSummary } from "$lib/components/repo/types";
	import { statusCounts, STATUS_ORDER } from "./pipeline";
	import PipelineStatusIcon from "./PipelineStatusIcon.svelte";

	interface Props {
		pipeline: PipelineSummary;
		class?: string;
	}

	let { pipeline, class: className }: Props = $props();

	// one arc per status that actually occurs, laid out clockwise in STATUS_ORDER
	const arcs = $derived.by(() => {
		const counts = statusCounts(pipeline);
		const total = pipeline.workflows.length;
		let offset = 0;
		return STATUS_ORDER.filter((status) => counts[status] > 0).map((status) => {
			const length = (counts[status] / total) * CIRCUMFERENCE;
			const arc = { status, length, offset };
			offset += length;
			return arc;
		});
	});

	const classes = pipelineSymbol();
</script>

{#if arcs.length === 0}
	<!-- no spindle has reported a workflow yet, so there is nothing to apportion -->
	<Hourglass class={classes.waiting({ class: className })} aria-hidden="true" />
{:else if arcs.length === 1}
	<!-- every workflow agrees: a full ring of one colour says less than the status' own icon -->
	<PipelineStatusIcon
		status={arcs[0].status}
		colored
		class={classes.icon({ class: className })}
	/>
{:else}
	<!-- the arcs always add up to the whole circle, so the ring needs no track under them -->
	<svg class={classes.ring({ class: className })} viewBox="0 0 20 20" aria-hidden="true">
		{#each arcs as arc (arc.status)}
			<circle
				cx="10"
				cy="10"
				r={RADIUS}
				fill="none"
				stroke-width="2"
				class={STATUS_STROKES[arc.status]}
				stroke-dasharray="{arc.length} {CIRCUMFERENCE - arc.length}"
				stroke-dashoffset={-arc.offset}
			/>
		{/each}
	</svg>
{/if}
