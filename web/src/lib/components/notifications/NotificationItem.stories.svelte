<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import NotificationItem from "#lib/components/notifications/NotificationItem.svelte";
	import { notifications } from "#lib/components/notifications/mock.ts";
	import type { NotificationSummary } from "#lib/components/notifications/types.ts";

	const mention = notifications[0];
	const starred = notifications[2];
	const merged = notifications[6];
	const followed = notifications[4];

	const { Story } = defineMeta({
		title: "Notifications/NotificationItem",
		component: NotificationItem,
		tags: ["autodocs"],
		args: { notification: mention, onToggleRead: fn() }
	});

	const read = (n: NotificationSummary): NotificationSummary => ({ ...n, read: true });

	const frame =
		"grid grid-cols-[auto_minmax(0,1fr)_auto] gap-x-md divide-y divide-border-default overflow-hidden rounded-md border border-border-default";
</script>

<Story name="Unread" args={{ notification: mention }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Read" args={{ notification: read(mention) }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Star" args={{ notification: starred }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Follow" args={{ notification: followed }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Merged pull" args={{ notification: merged }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Every type">
	{#snippet template(args)}
		<div class={frame}>
			{#each notifications as notification (notification.uri)}
				<NotificationItem {notification} onToggleRead={args.onToggleRead} />
			{/each}
		</div>
	{/snippet}
</Story>
