<script lang="ts">
	import { resolve } from "$app/paths";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { formatCount } from "#lib/format.ts";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		title: string;
		href?: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		count?: number;
		approximate?: boolean;
		compact?: boolean;
	}

	let { title, href, icon, count, approximate = false, compact = false }: Props = $props();
	const Glyph = $derived(icon);
	const formattedCount = $derived(
		count === undefined
			? undefined
			: approximate && count > 0
				? `${formatCount(count)}+`
				: formatCount(count)
	);
</script>

{#if compact && href && count !== 0}
	<Button
		variant="ghost"
		size="small"
		href={resolve(href as "/")}
		aria-label={title}
		icon={Glyph}
		class="-mx-1.75 font-bold"
	>
		{formattedCount}
	</Button>
{:else if compact}
	<!-- nothing to list at zero, so the count is only text -->
	<span
		class="inline-flex items-center gap-2xs typography-paragraph-small font-bold text-foreground-default"
	>
		<Glyph class="size-3.5 shrink-0" aria-hidden="true" />
		{formattedCount}
		<span class="sr-only">{title}</span>
	</span>
{:else}
	<span
		class="flex items-center gap-xs typography-paragraph-regular font-medium text-foreground-default"
	>
		<Glyph class="size-3.5 shrink-0" aria-hidden="true" />
		<span>{title}</span>
		{#if count !== undefined}
			<span class="mt-px rounded-md bg-background-inset px-2xs typography-paragraph-small">
				{formattedCount}
			</span>
		{/if}
	</span>
{/if}
