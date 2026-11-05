<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import { Skeleton } from "skullet/svelte";
	import { trendingSkeleton } from "#lib/components/timeline/samples.ts";
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import TrendingReposList from "#lib/components/timeline/TrendingReposList.svelte";
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	<div class="rounded-b bg-background-default py-2xs">
		<Skeleton loading>
			<TrendingReposList repos={trendingSkeleton} />
		</Skeleton>
	</div>
</PreviewCard>
