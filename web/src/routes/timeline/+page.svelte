<script lang="ts">
	import { page } from "$app/state";
	import TimelineView from "$lib/components/timeline/TimelineView.svelte";
	import { createTimelineFeed } from "$lib/components/timeline/timelineFeed.svelte";

	const followingOnly = $derived(page.url.searchParams.get("following") === "true");
	const feedState = createTimelineFeed({ followingOnly: () => followingOnly });
</script>

<svelte:head>
	<title>Timeline &middot; Tangled</title>
</svelte:head>

<TimelineView
	feed={feedState.feed}
	trending={feedState.trending}
	loading={feedState.loading}
	trendingLoading={feedState.trendingLoading}
	followingOnly={followingOnly && feedState.signedIn}
	signedIn={feedState.signedIn}
	basePath="/timeline"
/>
