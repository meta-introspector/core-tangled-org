<script lang="ts">
	import { browser } from "$app/env";
	import { invalidateAll } from "$app/navigation";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { loadFollowingFeed } from "#lib/components/timeline/load.ts";
	import { followingOnlyAt } from "#lib/components/timeline/timelineFollowing.svelte.ts";
	// static, so guests get its chunk and css preloaded with the page rather than fetched
	// after the load (it's the lcp); the signed-in timeline is the one +page.ts imports
	import LiveLanding, { landingMeta } from "#lib/components/landing/LiveLanding.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
	const signedIn = $derived(Boolean(auth.currentUser));
	const followingOnly = $derived(followingOnlyAt(page.url));
	let followingFeed = $derived(
		browser && followingOnly && signedIn
			? loadFollowingFeed(auth, data.publicConfig.bobbinUrl)
			: undefined
	);
	const feed = $derived(followingOnly && signedIn ? followingFeed : data.feed);
	const refresh = () => {
		if (followingFeed) followingFeed = loadFollowingFeed(auth, data.publicConfig.bobbinUrl);
		else void invalidateAll();
	};
</script>

<Meta {...landingMeta} />

<!-- keyed off the load's data, which a sign-out's refresh swaps, so the page is never empty -->
{#if data.landing}
	<LiveLanding bobbinUrl={data.publicConfig.bobbinUrl} />
{:else if data.Timeline}
	<data.Timeline
		{feed}
		trending={data.trending}
		announcements={data.announcements}
		followingOnly={followingOnly && signedIn}
		{signedIn}
		basePath="/"
		onRefresh={refresh}
	/>
{/if}
