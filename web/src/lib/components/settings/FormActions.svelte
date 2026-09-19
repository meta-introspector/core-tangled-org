<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		start?: Snippet;
		children: Snippet;
	}

	let { start, children }: Props = $props();
</script>

<div class="flex w-full items-start gap-xs {start ? 'justify-between' : 'justify-end'}">
	{#if start}
		<div class="flex items-center gap-xs">{@render start()}</div>
	{/if}
	<div class="flex items-center gap-xs">{@render children()}</div>
</div>
