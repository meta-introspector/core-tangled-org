<script lang="ts">
	import BellOff from "$icon/bell-off";
	import Inbox from "$icon/inbox";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";
	import LayerCardSecondary from "#lib/components/ui/LayerCardSecondary.svelte";
	import NotificationItem from "#lib/components/notifications/NotificationItem.svelte";
	import notificationsNotificationlistSkeletonFixture from "#lib/bones/notifications-notificationlist--skeleton-fixture.bones.json";
	import notificationsListSkeletonFixture from "#lib/bones/notifications-notificationlist--list-skeleton-fixture.bones.json";
	import notificationsSociallistSkeletonFixture from "#lib/bones/notifications-notificationlist--social-skeleton-fixture.bones.json";
	import Bones from "#lib/components/ui/Bones.svelte";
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

	const empty = $derived(notifications.length === 0);
	const skeleton = $derived(
		title === "social"
			? notificationsSociallistSkeletonFixture
			: title
				? notificationsNotificationlistSkeletonFixture
				: notificationsListSkeletonFixture
	);
</script>

{#if loading}
	<Bones capture={skeleton} />
{:else if title || unreadCount > 0}
	<LayerCard as="section" class="self-start">
		<LayerCardSecondary class="justify-between">
			<h2 class="typography-paragraph-regular font-medium text-foreground-default capitalize">
				{title}
			</h2>
			{#if unreadCount > 0}
				<span
					class="flex h-5 min-w-5 items-center justify-center rounded-full bg-background-info-emphasis px-2xs typography-paragraph-small text-foreground-on-info-emphasis"
				>
					{formatCount(unreadCount)}
				</span>
			{/if}
		</LayerCardSecondary>
		<LayerCardPrimary padding="none" class="[--panel-border:0px]">
			{@render list()}
		</LayerCardPrimary>
	</LayerCard>
{:else}
	<div
		class="overflow-hidden bg-background-default {border
			? 'rounded-md border border-border-default'
			: ''}"
	>
		{@render list()}
	</div>
{/if}

{#snippet list()}
	{#if empty}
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
			{#each notifications as notification (notification.uri)}
				<NotificationItem {notification} {onToggleRead} />
			{/each}
		</div>
	{/if}
{/snippet}
