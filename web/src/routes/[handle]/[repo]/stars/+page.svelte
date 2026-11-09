<script lang="ts">
	import Star from "$icon/star";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
	import StarredBy from "#lib/components/repo/StarredBy.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import { skeletonStarrers } from "#lib/components/repo/StarredBy.samples.ts";

	let { data } = $props();
</script>

<ListPanel>
	<Skeleton
		data={data.starrers}
		sample={skeletonStarrers}
		label="Loading stars"
		errorMessage={rethrow}
	>
		{#snippet children(starrers)}
			<h2 class="p-md">
				<PanelHeader title="Stargazers" icon={Star} count={await data.total} />
			</h2>
			{#if starrers.length === 0}
				<EmptyState
					message="No stars yet."
					border={false}
					class="border-t border-border-default"
				/>
			{:else}
				<div class={[listRows, "border-t border-border-default"]}>
					{#each starrers as starrer (starrer.did)}
						<StarredBy {...starrer} />
					{/each}
				</div>
			{/if}
		{/snippet}
	</Skeleton>

	<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
</ListPanel>
