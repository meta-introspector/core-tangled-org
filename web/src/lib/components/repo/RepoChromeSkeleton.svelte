<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import { accessFor } from "#lib/api/access.ts";
	import RepoChrome from "#lib/components/repo/RepoChrome.svelte";
	import { chromeCounts, chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";

	let { bare = false }: { bare?: boolean } = $props();
</script>

<Skeleton loading class={bare ? undefined : "-mb-px"}>
	<RepoChrome
		repo={chromeRepo}
		counts={chromeCounts}
		viewerStarRkey={null}
		viewerSubscriptionRkey={null}
		source={null}
		knotInfo={{ needsUpgrade: null }}
		access={accessFor("owner")}
		activeTab="overview"
		showTabs={!bare}
	/>
</Skeleton>
