<script lang="ts">
	import type { Snippet } from "svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		title?: string;
		titleSize?: "regular" | "large";
		description?: string | string[];
		action?: Snippet;
		separator?: boolean;
		children?: Snippet;
	}

	let {
		title,
		titleSize = "regular",
		description,
		action,
		separator = false,
		children
	}: Props = $props();

	const lines = $derived(
		description === undefined ? [] : Array.isArray(description) ? description : [description]
	);
</script>

<div class="flex w-full flex-col gap-4">
	{#if title || lines.length > 0 || action}
		<div
			class="flex w-full flex-col gap-2 sm:flex-row sm:items-end sm:justify-between sm:gap-16"
		>
			<div class="flex min-w-0 flex-col">
				{#if title}
					<span
						class="{titleSize === 'large'
							? 'typography-paragraph-large'
							: 'typography-paragraph-regular'} text-foreground-default"
					>
						{title}
					</span>
				{/if}
				{#each lines as line (line)}
					<p class="typography-paragraph-regular text-foreground-muted">{line}</p>
				{/each}
			</div>
			{#if action}
				<div class="flex shrink-0 items-center gap-2 self-end sm:self-auto">
					{@render action()}
				</div>
			{/if}
		</div>
	{/if}
	{#if separator}
		<Separator />
	{/if}
	{#if children}
		{@render children()}
	{/if}
</div>
