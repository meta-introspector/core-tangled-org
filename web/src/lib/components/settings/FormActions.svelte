<script lang="ts">
	import type { Snippet } from "svelte";

	interface Props {
		start?: Snippet;
		children: Snippet;
	}

	let { start, children }: Props = $props();
</script>

<div class="flex w-full flex-wrap items-start gap-xs {start ? 'justify-between' : 'justify-end'}">
	{#if start}
		<div class="flex flex-wrap items-center gap-xs">{@render start()}</div>
	{/if}
	<div class="ml-auto flex flex-wrap items-center justify-end gap-xs">{@render children()}</div>
</div>
