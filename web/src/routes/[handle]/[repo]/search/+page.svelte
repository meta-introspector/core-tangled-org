<script lang="ts">
	import type { Snapshot } from "@sveltejs/kit";
	import CodeSearchView from "#lib/components/search/CodeSearchView.svelte";
	import type { CodeSearchSnapshot } from "#lib/components/search/codeSearch.svelte.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();

	let view = $state<CodeSearchView>();
	// Back can restore before the repo resolves and the view mounts, so hold the pages until it does
	let saved = $state<CodeSearchSnapshot | null>(null);
	$effect(() => {
		if (!view || !saved) return;
		view.snapshot.restore(saved);
		saved = null;
	});

	export const snapshot: Snapshot<CodeSearchSnapshot | null> = {
		capture: () => view?.snapshot.capture() ?? null,
		restore: (pages) => (saved = pages)
	};
</script>

<Pending>
	{#snippet skeleton()}
		<!-- the search bar over a few file matches -->
		<Card class="flex flex-col gap-sm" aria-hidden="true">
			<div class="h-8 bone-pulse rounded-md bg-background-muted"></div>
			{#each [0, 1, 2] as row (row)}
				<div class="h-24 bone-pulse rounded-md bg-background-muted"></div>
			{/each}
		</Card>
	{/snippet}
	{@const repo = await data.repo}
	<CodeSearchView
		bind:this={view}
		query={data.query}
		repo={{
			ownerHandle: repo.ownerHandle,
			repoName: repo.name,
			repoDid: repo.repoDid
		}}
	/>
</Pending>
