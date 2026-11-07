<script lang="ts">
	import { page } from "$app/state";
	import StarredBy from "#lib/components/repo/StarredBy.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import bonesStarredBySkeletonFixture from "#lib/bones/bones-starredby--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<ListPanel>
	<Pending key={page.url.search}>
		{#snippet skeleton()}
			<Bones capture={bonesStarredBySkeletonFixture} />
		{/snippet}
		{@const starrers = await data.starrers}
		{#if starrers.length === 0}
			<EmptyState message="No stars yet." border={false} />
		{:else}
			<div class={listRows}>
				{#each starrers as starrer (starrer.did)}
					<StarredBy {...starrer} />
				{/each}
			</div>
		{/if}
	</Pending>

	<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
</ListPanel>
