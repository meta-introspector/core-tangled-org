<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import NotificationList from "#lib/components/notifications/NotificationList.svelte";
	import { notificationCategory } from "#lib/components/notifications/notification.ts";
	import { notifications } from "#lib/components/notifications/mock.ts";
	import {
		socialSkeleton,
		workSkeleton
	} from "#lib/components/notifications/NotificationList.samples.ts";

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
	args={{ notifications: workSkeleton, title: "work", unreadCount: 2 }}
/>

<Story
	name="Social skeleton fixture"
	args={{ notifications: socialSkeleton, title: "social", unreadCount: 0 }}
/>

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
