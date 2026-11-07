<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { resolve } from "$app/paths";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import { tv } from "tailwind-variants";
	import { toLines } from "#lib/components/settings/descriptionLines.ts";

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

	const row = tv({
		slots: {
			base: "flex min-h-2xl w-full justify-between",
			text: "flex min-w-0 flex-col gap-2xs",
			actions: "flex items-center gap-xs empty:hidden"
		},
		variants: {
			stack: {
				true: {
					base: "flex-col justify-center gap-xs sm:flex-row sm:justify-between sm:gap-md",
					actions: "w-full justify-end sm:w-auto sm:shrink-0"
				},
				false: {
					base: "flex-wrap gap-x-md gap-y-xs",
					text: "grow basis-48",
					actions: "ml-auto shrink-0"
				}
			},
			align: {
				start: {},
				center: {}
			}
		},
		compoundVariants: [
			{ align: "start", stack: false, class: { base: "items-start" } },
			{ align: "start", stack: true, class: { base: "sm:items-start" } },
			{ align: "center", stack: false, class: { base: "items-center" } },
			{ align: "center", stack: true, class: { base: "sm:items-center" } }
		]
	});

	const classes = $derived(row({ stack, align }));
	// a row with a destination follows its title from anywhere on the row; the hover
	// wash bleeds into the list's padding so it does not hug the text
	const base = $derived(
		href
			? clickableRow({ class: [classes.base(), "-mx-xs w-auto rounded-sm px-xs"] })
			: classes.base()
	);

	const Glyph = $derived(icon);
	const lines = $derived(toLines(description));
</script>

<div class={base} {@attach href ? rowLink : undefined}>
	{#if label}
		{@render label()}
	{:else}
		<span class={classes.text()}>
			<span class="flex min-w-0 flex-wrap items-center gap-xs">
				{#if Glyph}
					<Glyph class="size-3.5 shrink-0 text-foreground-default" aria-hidden="true" />
				{/if}
				{#if href}
					<RowLink
						href={resolve(href as "/")}
						class="min-w-0 typography-paragraph-regular wrap-anywhere">{title}</RowLink
					>
				{:else}
					<span
						data-testid="settingsRowTitle"
						class="min-w-0 typography-paragraph-regular wrap-anywhere text-foreground-default"
						>{title}</span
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
					<span class="typography-paragraph-regular wrap-anywhere text-foreground-muted"
						>{line}</span
					>
				{/each}
			{/if}
		</span>
	{/if}
	{#if children}
		<div class={classes.actions()}>
			{@render children()}
		</div>
	{/if}
</div>
