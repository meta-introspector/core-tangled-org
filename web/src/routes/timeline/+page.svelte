<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import TimelineView from "#lib/components/timeline/TimelineView.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
	const signedIn = $derived(Boolean(auth.currentUser));
	const followingOnly = $derived(page.url.searchParams.get("following") === "true");
</script>

<Meta noindex title="Timeline" />

<TimelineView
	feed={data.feed}
	trending={data.trending}
	followingOnly={followingOnly && signedIn}
	{signedIn}
	basePath="/timeline"
/>
