<script lang="ts">
	import History from "$icon/history";
	import Route from "$icon/route";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import PreviewCard from "$lib/components/timeline/PreviewCard.svelte";
	import PreviewEmpty from "$lib/components/timeline/PreviewEmpty.svelte";
	import RecentItem, { recentPath } from "$lib/components/timeline/RecentItem.svelte";
	import type { RecentItemData } from "$lib/components/timeline/types";

	let { items = [] }: { items?: RecentItemData[] } = $props();
</script>

<PreviewCard title="Recents" icon={History}>
	{#if items.length > 0}
		<div class="relative flex flex-col rounded-b bg-background-default">
			<!-- the thread the avatars and badges sit on, centred on the icon column -->
			<div class="absolute inset-y-0 w-px bg-border-default" style="left: 1.875rem"></div>
			{#each items as item (recentPath(item))}
				<RecentItem {item} />
			{/each}
		</div>
	{:else}
		<PreviewEmpty icon={Route}>
			<EmptyState size="inline" message="No recent pages yet." class="justify-center" />
		</PreviewEmpty>
	{/if}
</PreviewCard>
