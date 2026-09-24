<script lang="ts">
	import type { Snippet } from "svelte";
	import Card from "$lib/components/ui/Card.svelte";

	let {
		header,
		children,
		padded = true
	}: { header: Snippet; children: Snippet; padded?: boolean } = $props();
</script>

<Card border background padding="none">
	<div
		class="flex flex-wrap items-center gap-1.25 border-b border-border-default px-sm py-xs text-foreground-muted"
	>
		{@render header()}
	</div>
	<div class={padded ? "p-md pt-sm" : undefined}>
		{@render children()}
	</div>
</Card>
