<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotificationList from "./NotificationList.svelte";
	import { notificationCategory } from "./notification";
	import { notifications } from "./mock";

	const work = notifications.filter((n) => notificationCategory(n.type) === "work");
	const social = notifications.filter((n) => notificationCategory(n.type) === "social");

	const { Story } = defineMeta({
		title: "Notifications/NotificationList",
		component: NotificationList,
		tags: ["autodocs"],
		args: { notifications },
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
