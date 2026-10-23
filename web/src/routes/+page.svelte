<script lang="ts">
	import { invalidateAll } from "$app/navigation";
	import { page } from "$app/state";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { loadLiveActivity } from "#lib/components/landing/hero/activity.ts";
	import type { Notification } from "#lib/components/landing/hero/notifications.ts";
	import { loadLiveUpdates, type Update } from "#lib/components/landing/updates/updates.ts";
	// static, so guests get its chunk and css preloaded with the page rather than fetched
	// after the load (it's the lcp); the signed-in timeline is the one +page.ts imports
	import { loadFollowingFeed } from "#lib/components/timeline/load.ts";
	import Landing from "#lib/components/landing/Landing.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
	const signedIn = $derived(Boolean(auth.currentUser));
	const followingOnly = $derived(page.url.searchParams.get("following") === "true");
	let followingFeed = $state<ReturnType<typeof loadFollowingFeed>>();
	$effect(() => {
		followingFeed =
			followingOnly && signedIn
				? loadFollowingFeed(auth, data.publicConfig.bobbinUrl)
				: undefined;
	});
	const feed = $derived(followingFeed ?? data.feed);
	const refresh = () => {
		if (followingFeed) followingFeed = loadFollowingFeed(auth, data.publicConfig.bobbinUrl);
		else void invalidateAll();
	};

	let activity = $state<Notification[] | null>();
	let updates = $state<Update[] | null>();

	$effect(() => {
		if (!data.landing) return;
		const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
		void loadLiveActivity(ctx).then((live) => (activity = live));
		void loadLiveUpdates(fetch).then((live) => (updates = live));
	});

	const DESCRIPTION =
		"Tangled is your open, federated code forge for the next decade. Host your code anywhere, review in stacks and run CI on your own machines.";

	const webAppJsonLd = {
		"@context": "https://schema.org",
		"@type": "WebApplication",
		name: "Tangled",
		url: "https://tangled.org",
		applicationCategory: "DeveloperApplication",
		operatingSystem: "All",
		description: DESCRIPTION
	};
</script>

<Meta
	title="Tangled · Your code forge for the next decade"
	description={DESCRIPTION}
	canonical="https://tangled.org"
	jsonLd={webAppJsonLd}
/>

<!-- keyed off the load's data, which a sign-out's refresh swaps, so the page is never empty -->
{#if data.landing}
	<Landing {activity} {updates} />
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
