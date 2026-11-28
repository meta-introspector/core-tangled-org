<script lang="ts">
	import type { Snippet } from "svelte";
	import type { ColorToken } from "#lib/components/editor/cssSwatches.ts";

	let {
		line,
		center,
		tokens,
		swatch
	}: {
		line: number;
		center: number;
		tokens: ColorToken[];
		swatch: Snippet<[ColorToken, number]>;
	} = $props();

	let first = $state(0);
	const windowSize = 32;
	let start = $derived(Math.min(first, Math.max(0, tokens.length - windowSize)));
	let visible = $derived(tokens.slice(start, start + windowSize));

	function scroll(event: Event & { currentTarget: HTMLElement }) {
		if (tokens.length <= windowSize) return;
		const { scrollLeft, scrollWidth } = event.currentTarget;
		first = Math.max(0, Math.floor((scrollLeft / scrollWidth) * tokens.length) - 4);
	}
</script>

<div
	class="absolute inset-x-0 -translate-y-1/2 scrollbar-none overflow-x-auto"
	style:top={`${center}px`}
	onscroll={scroll}
>
	<div
		class="flex w-max gap-0.5"
		style:padding-inline-start={`calc(var(--spacing) * ${0.5 + start * 4.5})`}
		style:padding-inline-end={`calc(var(--spacing) * ${0.5 + (tokens.length - start - visible.length) * 4.5})`}
	>
		{#each visible as token, i (start + i)}
			{@render swatch(token, line)}
		{/each}
	</div>
</div>
