<script lang="ts">
	import type { RepoAccess } from "#lib/api/access.ts";
	import type {
		KnotInfo,
		RepoCounts,
		RepoHeaderInfo,
		RepoSource
	} from "#lib/components/repo/types.ts";
	import RepoHeader from "#lib/components/repo/RepoHeader.svelte";
	import RepoTabs from "#lib/components/repo/RepoTabs.svelte";

	interface Props {
		// awaited here, below the layout's boundary, so the navigation is never held
		repo: RepoHeaderInfo | Promise<RepoHeaderInfo>;
		counts: Promise<RepoCounts> | RepoCounts;
		viewerStarRkey: Promise<string | null> | string | null;
		viewerSubscriptionRkey: Promise<string | null> | string | null;
		source: Promise<RepoSource | null> | RepoSource | null;
		knotInfo: Promise<KnotInfo> | KnotInfo;
		access: RepoAccess | Promise<RepoAccess>;
		activeTab: string;
		privateReposPreview?: boolean;
		showTabs?: boolean;
	}

	let {
		repo: repoField,
		counts,
		viewerStarRkey,
		viewerSubscriptionRkey,
		source,
		knotInfo,
		access,
		activeTab,
		privateReposPreview,
		showTabs = true
	}: Props = $props();

	const repo = $derived(await repoField);
</script>

<RepoHeader
	{repo}
	{counts}
	{access}
	{privateReposPreview}
	{viewerStarRkey}
	{viewerSubscriptionRkey}
	{source}
	{knotInfo}
/>
{#if showTabs}
	<RepoTabs {repo} {counts} {access} active={activeTab} />
{/if}
