<script lang="ts">
	import StarredBy from "$lib/components/repo/StarredBy.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import RoutePagination from "$lib/components/ui/RoutePagination.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import bonesStarredBySkeletonFixture from "$lib/bones/bones-starredby--skeleton-fixture.bones.json";

	let { data } = $props();
</script>

<TabPanel class="flex flex-col gap-4">
	<Pending>
		{#snippet skeleton()}
			<div class="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
				<Bones capture={bonesStarredBySkeletonFixture} repeat={6} />
			</div>
		{/snippet}
		{@const starrers = await data.starrers}
		{#if starrers.length === 0}
			<EmptyState message="No stars yet." />
		{:else}
			<div class="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
				{#each starrers as starrer (starrer.did)}
					<StarredBy {...starrer} />
				{/each}
			</div>
		{/if}
	</Pending>

	<RoutePagination page={data.page} pageCount={data.pageCount} />
</TabPanel>
