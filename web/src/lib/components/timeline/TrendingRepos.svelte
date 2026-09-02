<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import type { RepoCardData } from "$lib/components/profile/types";
	import PreviewCard from "$lib/components/timeline/PreviewCard.svelte";
	import TrendingReposList from "$lib/components/timeline/TrendingReposList.svelte";

	let { repos }: { repos: RepoCardData[] } = $props();
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	<TrendingReposList {repos} />
</PreviewCard>
