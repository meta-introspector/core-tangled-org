<script lang="ts">
	import StarredBy from "#lib/components/repo/StarredBy.svelte";
	import { Skeleton } from "skullet/svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { skeletonStarrers } from "#lib/components/repo/StarredBy.samples.ts";

	let { data } = $props();
</script>

<Card class="flex flex-col gap-md">
	<Skeleton
		data={data.starrers}
		sample={skeletonStarrers}
		label="Loading stars"
		errorMessage={rethrow}
	>
		{#snippet children(starrers)}
			{#if starrers.length === 0}
				<EmptyState message="No stars yet." />
			{:else}
				<div class="grid grid-cols-1 gap-md md:grid-cols-2 lg:grid-cols-3">
					{#each starrers as starrer (starrer.did)}
						<StarredBy {...starrer} />
					{/each}
				</div>
			{/if}
		{/snippet}
	</Skeleton>

	<RoutePagination page={data.page} pageCount={data.pageCount} />
</Card>
