<script lang="ts">
	import BellOff from "$icon/bell-off";
	import Inbox from "$icon/inbox";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import LayerCardSecondary from "#lib/components/ui/LayerCardSecondary.svelte";
	import NotificationItem from "#lib/components/notifications/NotificationItem.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import {
		socialSkeleton,
		workSkeleton
	} from "#lib/components/notifications/NotificationList.samples.ts";
	import { formatCount } from "#lib/format.ts";
	import type { NotificationSummary, ReadFilter } from "#lib/components/notifications/types.ts";

	interface Props {
		notifications?: NotificationSummary[];
		title?: string;
		unreadCount?: number;
		readFilter?: ReadFilter;
		border?: boolean;
		loading?: boolean;
		onToggleRead?: (uri: string, read: boolean) => void;
	}

	let {
		notifications = [],
		title,
		unreadCount = 0,
		readFilter = "inbox",
		border = true,
		loading = false,
		onToggleRead
	}: Props = $props();
</script>

<Skeleton
	data={loading ? null : notifications}
	sample={title === "social" ? socialSkeleton : workSkeleton}
>
	{#snippet children(items: NotificationSummary[])}
		{@render body(items)}
	{/snippet}
</Skeleton>

{#snippet body(items: NotificationSummary[])}
	{#if title || unreadCount > 0}
		<LayerCard as="section" class="self-start">
			<LayerCardSecondary class="justify-between">
				<h2
					class="typography-paragraph-regular font-medium text-foreground-default capitalize"
				>
					{title}
				</h2>
				{#if unreadCount > 0}
					<span
						class="flex h-5 min-w-5 items-center justify-center rounded-full bg-background-info-emphasis px-2xs typography-paragraph-small text-foreground-on-emphasis"
					>
						{formatCount(unreadCount)}
					</span>
				{/if}
			</LayerCardSecondary>
			<LayerCardPrimary padding="none" class="[--panel-border:0px]">
				{@render list(items)}
			</LayerCardPrimary>
		</LayerCard>
	{:else}
		<div
			class="overflow-hidden bg-background-default {border
				? 'rounded-md border border-border-default'
				: ''}"
		>
			{@render list(items)}
		</div>
	{/if}
{/snippet}

{#snippet list(items: NotificationSummary[])}
	{#if items.length === 0}
		<EmptyState
			border={false}
			background={false}
			icon={readFilter === "unread" ? Inbox : BellOff}
			message={readFilter === "unread" ? "All caught up!" : "No notifications"}
		/>
	{:else}
		<div
			class="grid h-fit grid-cols-[auto_minmax(0,1fr)_auto] content-start gap-x-md p-2xs [--notification-radius:calc(var(--radius-md)-var(--panel-border,1px)-var(--spacing-2xs))]"
		>
			{#each items as notification (notification.uri)}
				<NotificationItem {notification} {onToggleRead} />
			{/each}
		</div>
	{/if}
{/snippet}
