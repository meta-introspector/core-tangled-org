<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { resolve } from "$app/paths";
	import Link from "$lib/components/ui/Link.svelte";
	import { toLines } from "$lib/components/settings/descriptionLines";

	interface Props {
		icon?: Component<SvelteHTMLElements["svg"]>;
		title?: string;
		href?: string;
		description?: string | string[];
		tags?: Snippet;
		meta?: Snippet;
		label?: Snippet;
		children?: Snippet;
		align?: "center" | "start";
		stack?: boolean;
	}

	let {
		icon,
		title,
		href,
		description,
		tags,
		meta,
		label,
		children,
		align = "center",
		stack = false
	}: Props = $props();

	const alignClass = $derived(
		align === "start"
			? stack
				? "sm:items-start"
				: "items-start"
			: stack
				? "sm:items-center"
				: "items-center"
	);

	const Glyph = $derived(icon);
	const lines = $derived(toLines(description));
</script>

<div
	class="flex min-h-8 w-full justify-between {stack
		? 'flex-col gap-2 sm:flex-row sm:gap-4'
		: 'gap-4'} {alignClass}"
>
	{#if label}
		{@render label()}
	{:else}
		<span class="flex min-w-0 flex-col gap-1">
			<span class="flex items-center gap-2">
				{#if Glyph}
					<Glyph class="size-3.5 shrink-0 text-foreground-default" aria-hidden="true" />
				{/if}
				{#if href}
					<Link href={resolve(href as "/")} variant="inherit">{title}</Link>
				{:else}
					<span class="typography-paragraph-regular text-foreground-default">{title}</span
					>
				{/if}
				{#if tags}
					{@render tags()}
				{/if}
			</span>
			{#if meta}
				{@render meta()}
			{:else}
				{#each lines as line (line)}
					<span class="typography-paragraph-regular text-foreground-muted">{line}</span>
				{/each}
			{/if}
		</span>
	{/if}
	{#if children}
		<div
			class="flex items-center gap-2 {stack
				? 'w-full justify-end sm:w-auto sm:shrink-0'
				: 'shrink-0'}"
		>
			{@render children()}
		</div>
	{/if}
</div>
