<script lang="ts">
	import { page } from "$app/state";
	import StarredBy from "#lib/components/repo/StarredBy.svelte";
	import { Skeleton } from "skullet/svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { skeletonStarrers } from "#lib/components/repo/StarredBy.samples.ts";

	let { data } = $props();
</script>

<Card class="flex flex-col gap-md">
	<Pending key={page.url.search}>
		{#snippet skeleton()}
			<Skeleton loading>
				<div class="grid grid-cols-1 gap-md md:grid-cols-2 lg:grid-cols-3">
					{#each skeletonStarrers as starrer, index (index)}
						<StarredBy {...starrer} />
					{/each}
				</div>
			</Skeleton>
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
