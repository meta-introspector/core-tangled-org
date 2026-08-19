<script lang="ts">
	import TimelineView from "$lib/components/timeline/TimelineView.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
</script>

<svelte:head>
	<title>Timeline &middot; Tangled</title>
</svelte:head>

<TimelineView
	feed={data.feed}
	trending={data.trending}
	followingOnly={data.followingOnly}
	signedIn={data.signedIn}
	basePath="/timeline"
/>
