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
		syncing?: Promise<boolean> | boolean;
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
		showTabs = true,
		syncing = false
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
{#await syncing then still}
	{#if still}
		<p
			class="border-b border-border-warning bg-background-subtle px-md py-2xs text-center typography-paragraph-small text-foreground-default"
			role="status"
		>
			This private repository is still syncing, so what's shown here is only part of it so
			far.
		</p>
	{/if}
{/await}
{#if showTabs}
	<RepoTabs {repo} {counts} {access} active={activeTab} />
{/if}
