<script lang="ts">
	import Clock from "$icon/clock";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { formatDuration } from "#lib/format.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import { totalDuration } from "#lib/components/repo/pipelines/pipeline.ts";

	interface Props {
		pipeline: PipelineSummary;
	}

	let { pipeline }: Props = $props();

	const duration = $derived(totalDuration(pipeline));
</script>

{#if duration > 0}
	<span class="inline-flex items-center gap-2xs">
		<Clock class="size-3.5 shrink-0" aria-hidden="true" />
		{formatDuration(duration)}
	</span>
{/if}
<TimeAgo value={pipeline.createdAt} />
