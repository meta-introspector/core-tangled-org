<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	interface Props {
		/** a plain-text label. leave it out and draw your own content through `label` */
		title?: string;
		/** give an array to get one line for each item */
		description?: string | string[];
		icon?: Component<SvelteHTMLElements["svg"]>;
		/** this replaces `title` and `icon` when the leading side is more than a label */
		label?: Snippet;
		children?: Snippet;
		/** put the control at the top and not at the center, for tall content on the right */
		align?: "center" | "start";
		/**
		 * move the trailing controls to their own line below sm. set this where the design
		 * does. that is a row with a 320px field, a row with a long identifier, or a row
		 * with a labeled button next to a wide leading block. a short label with a toggle
		 * stays on one line.
		 */
		stack?: boolean;
		class?: string;
	}

	let {
		title,
		description,
		icon,
		label,
		children,
		align = "center",
		stack = false,
		class: className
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
	const lines = $derived(
		description === undefined ? [] : Array.isArray(description) ? description : [description]
	);
</script>

<div
	class="flex min-h-8 w-full justify-between {stack
		? 'flex-col gap-2 sm:flex-row sm:gap-4'
		: 'gap-4'} {alignClass} {className ?? ''}"
>
	{#if label}
		{@render label()}
	{:else}
		<span class="flex min-w-0 flex-col">
			<span class="flex items-center gap-2">
				{#if Glyph}
					<Glyph class="size-3.5 shrink-0 text-foreground-default" aria-hidden="true" />
				{/if}
				<span class="typography-paragraph-regular text-foreground-default">{title}</span>
			</span>
			{#each lines as line (line)}
				<span class="typography-paragraph-regular text-foreground-muted">{line}</span>
			{/each}
		</span>
	{/if}
	{#if children}
		<!-- a field that needs the whole width sets `w-full sm:w-80` and fills the row -->
		<div
			class="flex items-center gap-2 {stack
				? 'w-full justify-end sm:w-auto sm:shrink-0'
				: 'shrink-0'}"
		>
			{@render children()}
		</div>
	{/if}
</div>
