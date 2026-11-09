<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import type { RepoCardData } from "#lib/components/profile/types.ts";
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import TrendingReposList from "#lib/components/timeline/TrendingReposList.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { trendingSkeleton } from "#lib/components/timeline/samples.ts";

	let {
		repos = []
	}: {
		repos?: RepoCardData[] | Promise<RepoCardData[]>;
	} = $props();
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	<Skeleton
		data={repos}
		sample={trendingSkeleton}
		label="Loading trending repositories"
		errorMessage={rethrow}
	>
		{#snippet children(resolved)}
			<TrendingReposList repos={resolved} />
		{/snippet}
	</Skeleton>
</PreviewCard>
