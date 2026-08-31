<script lang="ts">
	import type { Snippet } from "svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		start?: Snippet;
		end?: Snippet;
		/** the hairline under the toolbar, drawn in every Figma tab that has one */
		separator?: boolean;
	}

	let { start, end, separator = true }: Props = $props();
</script>

<div class="flex min-h-8 w-full items-center gap-4 {start ? 'justify-between' : 'justify-end'}">
	{#if start}
		{@render start()}
	{/if}
	{#if end}
		<div class="flex items-center gap-2">{@render end()}</div>
	{/if}
</div>
{#if separator}
	<Separator />
{/if}
