<script lang="ts">
	import Card, { type CardVariants } from "$lib/components/ui/Card.svelte";
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	interface Props {
		message: string;
		messageDirection: string;
		icon?: Component<SvelteHTMLElements["svg"]>;
		border?: CardVariants["border"];
		shadow?: CardVariants["shadow"];
		background?: CardVariants["background"];
		size?: "default" | "inline";
		class?: string;
		children?: Snippet;
	}

	let {
		message,
		messageDirection = "horizontal",
		icon,
		border = true,
		shadow = false,
		background = false,
		size = "default",
		class: className,
		children
	}: Props = $props();

	const Icon = $derived(icon);
</script>

{#if size === "inline"}
	<p
		class={[
			"flex items-center gap-2 typography-paragraph-regular text-foreground-muted",
			className
		]}
	>
		{message}{@render children?.()}
	</p>
{:else}
	<Card
		{border}
		{shadow}
		{background}
		padding="none"
		class="flex flex-col items-center justify-center gap-6 p-12 typography-paragraph-large text-foreground-subtle"
	>
		{#if Icon}
			<Icon class="size-16 text-foreground-disabled" aria-hidden="true" />
		{/if}
		<span class="flex items-center gap-3 {messageDirection === "vertical" && "flex-col"}">{message}{@render children?.()}</span>
	</Card>
{/if}
