<script lang="ts">
	import { page } from "$app/state";
	import StarredBy from "$lib/components/repo/StarredBy.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import RoutePagination from "$lib/components/ui/RoutePagination.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import bonesStarredBySkeletonFixture from "$lib/bones/bones-starredby--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<Card class="flex flex-col gap-md">
	<Pending key={page.url.search}>
		{#snippet skeleton()}
			<!-- the capture is a whole page of cards, grid included -->
			<Bones capture={bonesStarredBySkeletonFixture} />
		{/snippet}
		{@const starrers = await data.starrers}
		{#if starrers.length === 0}
			<EmptyState message="No stars yet." />
		{:else}
			<div class="grid grid-cols-1 gap-md md:grid-cols-2 lg:grid-cols-3">
				{#each starrers as starrer (starrer.did)}
					<StarredBy {...starrer} />
				{/each}
			</div>
		{/if}
	</Pending>

	<RoutePagination page={data.page} pageCount={data.pageCount} />
</Card>
