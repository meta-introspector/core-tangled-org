<script module lang="ts">
	import { tv } from "tailwind-variants";
	import type { PipelineStatus } from "#lib/components/repo/types.ts";

	export const STATUS_STROKES: Record<PipelineStatus, string> = {
		blocked: "stroke-foreground-muted",
		pending: "stroke-foreground-placeholder",
		running: "stroke-foreground-warning",
		success: "stroke-foreground-success",
		failed: "stroke-foreground-danger",
		timeout: "stroke-foreground-warning",
		cancelled: "stroke-foreground-muted"
	};

	export const pipelineSymbol = tv({
		slots: {
			waiting: "text-foreground-muted",
			ring: "-rotate-90"
		}
	});

	const RADIUS = 8;
	const CIRCUMFERENCE = 2 * Math.PI * RADIUS;
</script>

<script lang="ts">
	import StatusPending from "$icon/status-pending";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import { statusCounts, STATUS_ORDER } from "#lib/components/repo/pipelines/pipeline.ts";
	import PipelineStatusIcon from "#lib/components/repo/pipelines/PipelineStatusIcon.svelte";
	import {
		buttonIcon,
		getButtonIconSize,
		type ButtonIconVariants
	} from "#lib/components/ui/Button.svelte";

	interface Props {
		pipeline: PipelineSummary;
		class?: string;
		size?: ButtonIconVariants["size"];
	}

	let { pipeline, class: className, size }: Props = $props();

	const inheritedSize = getButtonIconSize();
	const iconClasses = $derived(buttonIcon({ size: size ?? inheritedSize?.() }));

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
	<StatusPending
		class={classes.waiting({ class: [iconClasses, className] })}
		aria-hidden="true"
	/>
{:else if arcs.length === 1}
	<PipelineStatusIcon status={arcs[0].status} colored {size} class={className} />
{:else}
	<svg
		class={classes.ring({ class: [iconClasses, className] })}
		viewBox="0 0 20 20"
		aria-hidden="true"
	>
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
