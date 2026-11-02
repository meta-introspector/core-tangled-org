<script lang="ts">
	import History from "$icon/history";
	import RouteOff from "$icon/route-off";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import PreviewEmpty from "#lib/components/timeline/PreviewEmpty.svelte";
	import RecentItem from "#lib/components/timeline/RecentItem.svelte";
	import { recentPath } from "#lib/components/timeline/recents.ts";
	import { Skeleton } from "skullet/svelte";
	import { recents } from "#lib/components/timeline/samples.ts";
	import type { RecentItemData } from "#lib/components/timeline/types.ts";

	let { items }: { items?: RecentItemData[] | Promise<RecentItemData[]> } = $props();
</script>

{#snippet content(resolvedItems: RecentItemData[])}
	{#if resolvedItems.length > 0}
		<div class="relative flex flex-col p-2xs">
			<div class="absolute inset-y-0 z-1 w-px bg-border-default" style="left: 1.375rem"></div>
			{#each resolvedItems as item (recentPath(item))}
				<RecentItem {item} />
			{/each}
		</div>
	{:else}
		<PreviewEmpty icon={RouteOff}>
			<EmptyState size="inline" message="No recent pages yet." class="justify-center" />
		</PreviewEmpty>
	{/if}
{/snippet}

{#snippet loadingRecents()}
	<Skeleton loading>
		{@render content(recents)}
	</Skeleton>
{/snippet}

<PreviewCard title="Recents" icon={History}>
	{#if items === undefined}
		{@render loadingRecents()}
	{:else if items instanceof Promise}
		<Pending>
			{#snippet skeleton()}
				{@render loadingRecents()}
			{/snippet}
			{@const resolved = await items}
			{@render content(resolved)}
		</Pending>
	{:else}
		{@render content(items)}
	{/if}
</PreviewCard>
