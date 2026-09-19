<script module lang="ts">
	export const listRows = "flex flex-col divide-y divide-border-default";
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import Card from "$lib/components/ui/Card.svelte";

	interface Props {
		toolbar?: Snippet;
		children: Snippet;
	}

	let { toolbar, children }: Props = $props();
</script>

<Card padding="none">
	{#if toolbar}
		<div class="border-b border-border-default p-sm">
			{@render toolbar()}
		</div>
	{/if}

	{@render children()}
</Card>
