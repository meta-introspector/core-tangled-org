<script lang="ts">
	import { page } from "$app/state";
	import ForkList from "#lib/components/repo/ForkList.svelte";
	import { Skeleton } from "skullet/svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { skeletonForks } from "#lib/components/repo/ForkList.samples.ts";

	let { data } = $props();
</script>

<Card class="flex flex-col gap-md">
	<Pending key={page.url.search}>
		{#snippet skeleton()}
			<Skeleton loading>
				<ForkList forks={skeletonForks} />
			</Skeleton>
		{/snippet}
		{@const forks = await data.forks}
		{#if forks.length === 0}
			<EmptyState message="No forks yet." />
		{:else}
			<ForkList {forks} />
		{/if}
	</Pending>

	<RoutePagination page={data.page} pageCount={data.pageCount} />
</Card>
