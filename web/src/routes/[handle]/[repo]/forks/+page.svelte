<script lang="ts">
	import ForkList from "#lib/components/repo/ForkList.svelte";
	import { Skeleton } from "skullet/svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { skeletonForks } from "#lib/components/repo/ForkList.samples.ts";

	let { data } = $props();
</script>

<Card class="flex flex-col gap-md">
	<Skeleton data={data.forks} sample={skeletonForks} label="Loading forks" errorMessage={rethrow}>
		{#snippet children(forks)}
			{#if forks.length === 0}
				<EmptyState message="No forks yet." />
			{:else}
				<ForkList {forks} />
			{/if}
		{/snippet}
	</Skeleton>

	<RoutePagination page={data.page} pageCount={data.pageCount} />
</Card>
