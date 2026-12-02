<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import NotificationToolbar from "#lib/components/notifications/NotificationToolbar.svelte";

	const { Story } = defineMeta({
		title: "Notifications/NotificationToolbar",
		component: NotificationToolbar,
		tags: ["autodocs"],
		args: { onMarkAllRead: fn() }
	});
</script>

<Story name="Inbox" />

<Story name="Unread" args={{ readFilter: "unread" }} />

<Story name="No notifications" args={{ hasNotifications: false }} />

<Story name="Can focus" args={{ canFocus: true, onFocus: fn() }} />
