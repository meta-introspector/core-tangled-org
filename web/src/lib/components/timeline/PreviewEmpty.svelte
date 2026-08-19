<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	let { icon, children }: { icon: Component<SvelteHTMLElements["svg"]>; children: Snippet } =
		$props();

	const Icon = $derived(icon);
</script>

<div
	class="rounded-b bg-background-canvas px-4 py-8 text-center typography-paragraph-small text-foreground-placeholder"
>
	<Icon class="mx-auto mb-3 size-10 text-foreground-disabled" aria-hidden="true" />
	{@render children()}
</div>
