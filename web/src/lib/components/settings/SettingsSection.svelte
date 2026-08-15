<script lang="ts">
	import type { Snippet } from "svelte";
	import SettingsList from "./SettingsList.svelte";

	interface Props {
		/** leave this out for the first card, which Figma draws without a label */
		title?: string;
		/** gap between the heading and its card — 12px on the user pages, 16 on repo */
		headingGap?: "3" | "4";
		framed?: boolean;
		children: Snippet;
	}

	let { title, headingGap = "3", framed = true, children }: Props = $props();

	const gapClass = $derived(headingGap === "4" ? "gap-4" : "gap-3");
</script>

<section class="flex w-full flex-col {gapClass}">
	{#if title}
		<h2 class="typography-heading-4 text-foreground-default">{title}</h2>
	{/if}
	{#if framed}
		<SettingsList>
			{@render children()}
		</SettingsList>
	{:else}
		{@render children()}
	{/if}
</section>
