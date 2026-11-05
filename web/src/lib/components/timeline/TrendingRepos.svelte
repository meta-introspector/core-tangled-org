<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import type { RepoCardData } from "#lib/components/profile/types.ts";
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import TrendingReposList from "#lib/components/timeline/TrendingReposList.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { Skeleton } from "skullet/svelte";
	import { trendingSkeleton } from "#lib/components/timeline/samples.ts";

	let {
		repos = []
	}: {
		repos?: RepoCardData[] | Promise<RepoCardData[]>;
	} = $props();
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	{#if repos instanceof Promise}
		<Pending>
			{#snippet skeleton()}
				<Skeleton loading>
					<TrendingReposList repos={trendingSkeleton} />
				</Skeleton>
			{/snippet}
			{@const resolved = await repos}
			<TrendingReposList repos={resolved} />
		</Pending>
	{:else}
		<TrendingReposList {repos} />
	{/if}
</PreviewCard>
