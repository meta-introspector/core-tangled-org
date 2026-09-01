<script lang="ts">
	import { getAuth } from "$lib/auth.svelte";
	import MarketingHome from "$lib/components/home/MarketingHome.svelte";
	import TimelineView from "$lib/components/timeline/TimelineView.svelte";
	import { createTimelineFeed } from "$lib/components/timeline/timelineFeed.svelte";

	const auth = getAuth();
	const signedIn = $derived(Boolean(auth.currentUser));
	const feedState = createTimelineFeed({
		followingOnly: () => false,
		enabled: () => signedIn
	});
</script>

<svelte:head>
	<title>Tangled &middot; The next-generation social coding platform</title>
	<meta name="description" content="The next-generation social coding platform." />
</svelte:head>

{#if signedIn}
	<TimelineView
		feed={feedState.feed}
		trending={feedState.trending}
		loading={feedState.loading}
		followingOnly={false}
		signedIn={feedState.signedIn}
		basePath="/"
	/>
{:else}
	<MarketingHome />
{/if}
