<script lang="ts">
	import { getAuth } from "$lib/auth.svelte";
	import MarketingHome from "$lib/components/home/MarketingHome.svelte";
	import TimelineView from "$lib/components/timeline/TimelineView.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
</script>

<svelte:head>
	<title>Tangled &middot; The next-generation social coding platform</title>
	<meta
		name="description"
		content="The next-generation social coding platform."
	/>
</svelte:head>

{#if auth.currentUser && data.timeline}
	<TimelineView {...data.timeline} basePath="/" />
{:else}
	<MarketingHome />
{/if}
