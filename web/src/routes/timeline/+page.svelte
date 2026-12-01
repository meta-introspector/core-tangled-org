<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { browser } from "$app/env";
	import { invalidateAll } from "$app/navigation";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import TimelineView from "#lib/components/timeline/TimelineView.svelte";
	import { loadFollowingFeed } from "#lib/components/timeline/load.ts";
	import { followingOnlyAt } from "#lib/components/timeline/timelineFollowing.svelte.ts";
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

<Meta noindex title="Timeline" />

<TimelineView
	{feed}
	trending={data.trending}
	announcements={data.announcements}
	followingOnly={followingOnly && signedIn}
	{signedIn}
	onboardingNudge
	basePath="/timeline"
	onRefresh={refresh}
/>
