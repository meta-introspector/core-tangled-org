<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotificationItem from "./NotificationItem.svelte";
	import { notifications } from "./mock";
	import type { NotificationSummary } from "./types";

	const mention = notifications[0];
	const starred = notifications[2];
	const merged = notifications[6];
	const followed = notifications[4];
	const knotInvite = notifications[7];
	const collaboratorInvite = notifications[8];

	const { Story } = defineMeta({
		title: "Notifications/NotificationItem",
		component: NotificationItem,
		tags: ["autodocs"],
		args: { notification: mention }
	});

	const read = (n: NotificationSummary): NotificationSummary => ({ ...n, read: true });

	// a row is a subgrid of NotificationList's columns, so it needs that grid around it
	const frame =
		"grid grid-cols-[auto_1fr_auto] gap-x-4 divide-y divide-border-default overflow-hidden rounded-sm border border-border-default";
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

<Story name="Knot invite" args={{ notification: knotInvite }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Collaboration invite" args={{ notification: collaboratorInvite }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Every type">
	{#snippet template()}
		<div class={frame}>
			{#each notifications as notification (notification.uri)}
				<NotificationItem {notification} onToggleRead={() => {}} />
			{/each}
		</div>
	{/snippet}
</Story>
