<script lang="ts">
	import { browser } from "$app/env";
	import type { Snippet } from "svelte";
	import { skeletonExit, trackSkeleton } from "#lib/components/ui/skeletonExit.ts";

	interface Props {
		/** omit to fill in silently, the boundary still owns the suspension */
		skeleton?: Snippet;
		/** without it the error propagates to the nearest +error.svelte */
		failed?: Snippet<[error: unknown]>;
		/** a new value remounts the boundary, so it shows the skeleton instead of holding the old content */
		key?: unknown;
		children: Snippet;
	}

	let { skeleton, failed: failedProp, key, children }: Props = $props();
</script>

<!-- keep the browser check, svelte throws the real children away on ssr if pending is set -->
<!-- failed has to be a direct child of the boundary to register as its snippet -->
{#key key}
	{#if failedProp}
		<svelte:boundary pending={browser ? gated : undefined}>
			{@render children()}
			{#snippet failed(error: unknown)}
				{@render failedProp(error)}
			{/snippet}
		</svelte:boundary>
	{:else}
		<svelte:boundary pending={browser ? gated : undefined}>
			{@render children()}
		</svelte:boundary>
	{/if}
{/key}

<!-- no delay here: load.ts already held the navigation for the window -->
{#snippet gated()}
	{#if skeleton}
		<div class="contents" data-skeleton {@attach trackSkeleton} out:skeletonExit|global>
			{@render skeleton()}
		</div>
	{/if}
{/snippet}
