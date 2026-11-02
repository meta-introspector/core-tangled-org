<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotificationToolbar from "#lib/components/notifications/NotificationToolbar.svelte";

	const { Story } = defineMeta({
		title: "Notifications/NotificationToolbar",
		component: NotificationToolbar,
		tags: ["autodocs"]
	});
</script>

<Story name="Inbox" />

<Story name="Unread" args={{ readFilter: "unread" }} />

<Story name="No notifications" args={{ hasNotifications: false }} />
