<script lang="ts">
	import type { ClassValue } from "svelte/elements";
	import { formatDuration } from "$lib/format";

	interface Props {
		/** epoch ms; nothing renders until the spindle has reported a start */
		start?: number;
		/** epoch ms; while absent the timer keeps counting */
		end?: number;
		/** off once the step can no longer finish; a step that never reported an end then shows nothing, because nobody knows when it died */
		running?: boolean;
		class?: ClassValue | null;
	}

	let { start, end, running = true, class: className }: Props = $props();

	let now = $state(Date.now());

	$effect(() => {
		if (!running || end !== undefined || start === undefined) return;
		const tick = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(tick);
	});

	const elapsed = $derived.by(() => {
		if (start === undefined || Number.isNaN(start)) return null;
		// counting from a start whose end never came measures how long ago the step
		// began, which grows forever and is not a duration
		if (end === undefined && !running) return null;
		return Math.max(0, (end ?? now) - start);
	});
</script>

{#if elapsed !== null}
	<span class={className}>{formatDuration(elapsed)}</span>
{/if}
