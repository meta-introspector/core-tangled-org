<script lang="ts">
	import type { RepoCounts, RepoInfo, RepoSource } from "$lib/components/repo/types";
	import RepoHeader from "$lib/components/repo/RepoHeader.svelte";
	import RepoTabs from "$lib/components/repo/RepoTabs.svelte";

	interface Props {
		// awaited here, below the layout's boundary, so the navigation is never held
		repo: RepoInfo | Promise<RepoInfo>;
		counts: Promise<RepoCounts> | RepoCounts;
		viewerStarRkey: Promise<string | null> | string | null;
		source: Promise<RepoSource | null> | RepoSource | null;
		activeTab: string;
		showTabs?: boolean;
	}

	let {
		repo: repoField,
		counts,
		viewerStarRkey,
		source,
		activeTab,
		showTabs = true
	}: Props = $props();

	const repo = $derived(await repoField);
</script>

<RepoHeader {repo} {counts} {viewerStarRkey} {source} />
{#if showTabs}
	<RepoTabs {repo} {counts} active={activeTab} />
{/if}
