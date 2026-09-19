<script lang="ts">
	import type { Snippet } from "svelte";
	import Card from "$lib/components/ui/Card.svelte";

	let { header, children }: { header: Snippet; children: Snippet } = $props();
</script>

<Card border background padding="none">
	<div
		class="flex flex-wrap items-center gap-1.25 border-b border-border-default px-sm py-xs text-foreground-muted"
	>
		{@render header()}
	</div>
	<div class="p-md pt-sm">
		{@render children()}
	</div>
</Card>
