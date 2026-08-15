<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	interface Props {
		icon?: Component<SvelteHTMLElements["svg"]>;
		title: string;
		tags?: Snippet;
		/** secondary lines below the title, for example fingerprints or "added 2 months ago" */
		meta?: Snippet;
		actions?: Snippet;
	}

	let { icon, title, tags, meta, actions }: Props = $props();

	const Glyph = $derived(icon);
</script>

<!-- The meta lines, for example fingerprints or URLs, must have the full width of a
     phone. So the buttons after them move below and stay aligned with the left side
     of the title. -->
<div
	class="flex min-h-8 w-full flex-col gap-2 sm:flex-row sm:items-center sm:justify-between sm:gap-4"
>
	<div class="flex min-w-0 flex-col gap-1">
		<div class="flex items-center gap-2">
			{#if Glyph}
				<Glyph class="size-3.5 shrink-0 text-foreground-default" aria-hidden="true" />
			{/if}
			<span class="typography-paragraph-regular text-foreground-default">{title}</span>
			{#if tags}
				{@render tags()}
			{/if}
		</div>
		{#if meta}
			{@render meta()}
		{/if}
	</div>
	{#if actions}
		<div class="flex shrink-0 items-center gap-2 self-start sm:self-auto">
			{@render actions()}
		</div>
	{/if}
</div>
