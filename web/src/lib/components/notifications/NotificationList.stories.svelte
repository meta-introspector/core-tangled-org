<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import NotificationList from "#lib/components/notifications/NotificationList.svelte";
	import NotificationItem from "#lib/components/notifications/NotificationItem.svelte";
	import { notificationCategory } from "#lib/components/notifications/notification.ts";
	import { notifications } from "#lib/components/notifications/mock.ts";

	const work = notifications.filter((n) => notificationCategory(n.type) === "work");
	const social = notifications.filter((n) => notificationCategory(n.type) === "social");

	const { Story } = defineMeta({
		title: "Notifications/NotificationList",
		component: NotificationList,
		tags: ["autodocs"],
		args: { notifications, onToggleRead: fn() },
		parameters: { auth: true }
	});
</script>

<Story name="Default" args={{ notifications }} />

<Story
	name="Work column"
	args={{ notifications: work, title: "work", unreadCount: work.filter((n) => !n.read).length }}
/>

<Story
	name="Social column"
	args={{
		notifications: social,
		title: "social",
		unreadCount: social.filter((n) => !n.read).length
	}}
/>

<Story name="Empty inbox" args={{ notifications: [], readFilter: "inbox" }} />

<Story name="Empty unread" args={{ notifications: [], readFilter: "unread" }} />

<Story
	name="Skeleton fixture"
	args={{ notifications: work.slice(0, 4), title: "work", unreadCount: 2 }}
	parameters={{
		bones: {
			class: "w-full max-w-120"
		}
	}}
>
	{#snippet template(args)}
		<NotificationList {...args} />
	{/snippet}
</Story>

<Story
	name="Social skeleton fixture"
	args={{ notifications: social.slice(0, 6), title: "social", unreadCount: 0 }}
	parameters={{
		bones: {
			class: "w-full max-w-120"
		}
	}}
>
	{#snippet template(args)}
		<NotificationList {...args} />
	{/snippet}
</Story>

<Story
	name="Panel row skeleton fixture"
	parameters={{
		bones: {
			class: "w-full max-w-144"
		}
	}}
>
	{#snippet template()}
		<div class="bg-background-default">
			<div
				class="grid h-fit grid-cols-[auto_minmax(0,1fr)_auto] content-start gap-x-md [--notification-radius:calc(var(--radius-md)-1px-var(--spacing-2xs))]"
			>
				<NotificationItem notification={notifications[0]} />
			</div>
		</div>
	{/snippet}
</Story>

<Story
	name="List skeleton fixture"
	args={{ notifications: notifications.slice(0, 5) }}
	parameters={{
		bones: {
			class: "w-full max-w-120"
		}
	}}
>
	{#snippet template(args)}
		<NotificationList {...args} />
	{/snippet}
</Story>

<Story name="Loading two-column">
	{#snippet template()}
		<div class="mx-auto hidden max-w-page p-md md:grid md:grid-cols-2 md:gap-xl">
			<NotificationList loading={true} title="work" />
			<NotificationList loading={true} title="social" />
		</div>
	{/snippet}
</Story>

<style>
	:global([data-notification] a::after) {
		display: none !important;
	}
</style>
