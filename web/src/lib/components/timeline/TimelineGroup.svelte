<script lang="ts" generics="E extends { uri: string }">
	import type { Snippet } from "svelte";
	import ArrowDown from "$icon/arrow-down";
	import User from "$lib/components/ui/User.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import TimelineCard from "$lib/components/timeline/TimelineCard.svelte";
	import type { TimelineEvent } from "$lib/components/timeline/group";
	import type * as ShTangledActorDefs from "$lib/api/lexicons/types/sh/tangled/actor/defs";

	const COLLAPSED_COUNT = 3;

	let {
		actor,
		verb,
		plural,
		items,
		name,
		row
	}: {
		actor: ShTangledActorDefs.ProfileViewBasic;
		verb: string;
		plural: string;
		items: TimelineEvent<E>[];
		name: Snippet<[E]>;
		row: Snippet<[E]>;
	} = $props();

	let expanded = $state(false);

	const visible = $derived(expanded ? items : items.slice(0, COLLAPSED_COUNT));
	const hidden = $derived(items.length - visible.length);
</script>

<TimelineCard padded={false}>
	{#snippet header()}
		<ProfilePopover did={actor.did}>
			<User handle={actor.handle} did={actor.did} link />
		</ProfilePopover>
		<span>{verb}</span>
		{#if items.length === 1}
			{@render name(items[0].event)}
		{:else}
			<span>{items.length} {plural}</span>
		{/if}
		<TimeAgo value={items[0].eventAt} class="text-foreground-subtle" />
	{/snippet}

	<div class="divide-y divide-border-default">
		{#each visible as item (item.event.uri)}
			<div class="p-md pt-sm">
				{@render row(item.event)}
			</div>
		{/each}
	</div>
	{#if hidden > 0}
		<div
			class="flex justify-center border-t border-border-default bg-background-subtle p-xs dark:bg-background-canvas"
		>
			<Button icon={ArrowDown} onclick={() => (expanded = true)}>
				Show {hidden} more {hidden === 1 ? "event" : "events"}
			</Button>
		</div>
	{/if}
</TimelineCard>
