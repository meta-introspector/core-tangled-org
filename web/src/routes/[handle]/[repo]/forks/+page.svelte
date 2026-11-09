<script lang="ts">
	import GitFork from "$icon/git-fork";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
	import ForkList from "#lib/components/repo/ForkList.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import { skeletonForks } from "#lib/components/repo/ForkList.samples.ts";

	let { data } = $props();
</script>

<ListPanel>
	<Skeleton data={data.forks} sample={skeletonForks} label="Loading forks" errorMessage={rethrow}>
		{#snippet children(forks)}
			<h2 class="p-md">
				<PanelHeader title="Forks" icon={GitFork} count={await data.total} />
			</h2>
			{#if forks.length === 0}
				<EmptyState
					message="No forks yet."
					border={false}
					class="border-t border-border-default"
				/>
			{:else}
				<ForkList {forks} class="border-t border-border-default" />
			{/if}
		{/snippet}
	</Skeleton>

	<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
</ListPanel>
