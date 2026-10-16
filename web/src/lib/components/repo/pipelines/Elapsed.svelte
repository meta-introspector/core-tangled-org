<script lang="ts">
	import type { ClassValue } from "svelte/elements";
	import { formatDuration } from "#lib/format.ts";

	interface Props {
		/** epoch ms; nothing renders until the spindle has reported a start */
		start?: number;
		/** epoch ms; while absent the timer keeps counting */
		end?: number;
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
		if (end === undefined && !running) return null;
		return Math.max(0, (end ?? now) - start);
	});
</script>

{#if elapsed !== null}
	<span class={className}>{formatDuration(elapsed)}</span>
{/if}
