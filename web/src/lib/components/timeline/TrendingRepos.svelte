<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import type { RepoCardData } from "$lib/components/profile/types";
	import PreviewCard from "./PreviewCard.svelte";
	import TrendingReposList from "./TrendingReposList.svelte";

	let { repos }: { repos: RepoCardData[] } = $props();
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	<TrendingReposList {repos} />
</PreviewCard>
