<script lang="ts">
	import { browser } from "$app/environment";
	import type { Snippet } from "svelte";

	interface Props {
		skeleton?: Snippet;
		failed?: Snippet<[error: unknown]>;
		children: Snippet;
	}

	let { skeleton, failed: failedProp, children }: Props = $props();
</script>

<!-- pending stays browser-only because a server-rendered pending branch would replace the page's ssr content -->
{#if failedProp}
	<svelte:boundary pending={browser ? skeleton : undefined}>
		{@render children()}
		{#snippet failed(error: unknown)}
			{@render failedProp(error)}
		{/snippet}
	</svelte:boundary>
{:else}
	<svelte:boundary pending={browser ? skeleton : undefined}>
		{@render children()}
	</svelte:boundary>
{/if}
