<script lang="ts">
	import BellOff from "$icon/bell-off";
	import Inbox from "$icon/inbox";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import NotificationItem from "./NotificationItem.svelte";
	import { groupNotificationsByDate, isEmpty } from "./notification";
	import { formatCount } from "$lib/format";
	import type { NotificationSummary, ReadFilter } from "./types";

	interface Props {
		notifications: NotificationSummary[];
		title?: string;
		unreadCount?: number;
		readFilter?: ReadFilter;
		onToggleRead?: (id: number, read: boolean) => void;
	}

	let {
		notifications,
		title,
		unreadCount = 0,
		readFilter = "inbox",
		onToggleRead
	}: Props = $props();

	const groups = $derived(groupNotificationsByDate(notifications));
	const empty = $derived(isEmpty(groups));

	const sections = $derived([
		{ label: "Today", items: groups.today },
		{ label: "This week", items: groups.thisWeek },
		{ label: "Older", items: groups.older }
	]);
</script>

<!--
	the list owns the columns and every row subscribes to them with subgrid, so the
	lead column measures the widest issue number in the whole list rather than the
	one number in its own row.
-->
<div
	class="grid h-fit grid-cols-[auto_1fr_auto] content-start gap-x-4 divide-y divide-border-default overflow-hidden rounded-sm border border-border-default"
>
	{#if title || unreadCount > 0}
		<div
			class="col-span-full flex items-center justify-between bg-background-default p-2 md:px-4"
		>
			<h2 class="typography-paragraph-small font-medium text-foreground-default capitalize">
				{title}
			</h2>
			{#if unreadCount > 0}
				<span
					class="flex h-5 min-w-5 items-center justify-center rounded-full bg-background-info-emphasis px-1 typography-paragraph-small text-foreground-on-emphasis"
				>
					{formatCount(unreadCount)}
				</span>
			{/if}
		</div>
	{/if}

	{#if empty}
		<div class="col-span-full">
			<EmptyState
				border={false}
				background
				icon={readFilter === "unread" ? Inbox : BellOff}
				message={readFilter === "unread" ? "All caught up!" : "No notifications"}
			/>
		</div>
	{:else}
		{#each sections as section (section.label)}
			{#if section.items.length > 0}
				<div
					class="col-span-full bg-background-subtle p-2 typography-paragraph-small text-foreground-muted md:px-4"
				>
					{section.label}
				</div>
				{#each section.items as notification (notification.id)}
					<NotificationItem {notification} {onToggleRead} />
				{/each}
			{/if}
		{/each}
	{/if}
</div>
