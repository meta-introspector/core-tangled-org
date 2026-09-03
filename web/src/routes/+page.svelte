<script lang="ts">
	import { page } from "$app/state";
	import { getAuth } from "$lib/auth.svelte";
	import MarketingHome from "$lib/components/home/MarketingHome.svelte";
	import TimelineView from "$lib/components/timeline/TimelineView.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
	const signedIn = $derived(Boolean(auth.currentUser));
	const followingOnly = $derived(page.url.searchParams.get("following") === "true");
</script>

<svelte:head>
	<title>Tangled &middot; The next-generation social coding platform</title>
	<meta name="description" content="The next-generation social coding platform." />
</svelte:head>

{#if signedIn}
	<TimelineView
		feed={data.feed}
		trending={data.trending}
		followingOnly={followingOnly && signedIn}
		{signedIn}
		basePath="/"
	/>
{:else}
	<MarketingHome />
{/if}
