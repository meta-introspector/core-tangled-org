<script lang="ts">
	import type { ClassValue } from "svelte/elements";
	import { formatDuration } from "$lib/format";

	interface Props {
		/** the start time in epoch milliseconds. nothing renders until the spindle reports a start time. */
		start?: number;
		/** the end time in epoch milliseconds. while it is missing, the timer keeps counting. */
		end?: number;
		class?: ClassValue | null;
	}

	let { start, end, class: className }: Props = $props();

	let now = $state(Date.now());

	$effect(() => {
		if (end !== undefined || start === undefined) return;
		const tick = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(tick);
	});

	const elapsed = $derived(
		start === undefined || Number.isNaN(start) ? null : Math.max(0, (end ?? now) - start)
	);
</script>

{#if elapsed !== null}
	<span class={className}>{formatDuration(elapsed)}</span>
{/if}
