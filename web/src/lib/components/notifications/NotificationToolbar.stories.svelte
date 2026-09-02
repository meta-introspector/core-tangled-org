<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import NotificationToolbar from "$lib/components/notifications/NotificationToolbar.svelte";

	const { Story } = defineMeta({
		title: "Notifications/NotificationToolbar",
		component: NotificationToolbar,
		tags: ["autodocs"],
		args: { readFilter: "inbox" }
	});
</script>

<Story name="Inbox" args={{ readFilter: "inbox" }} />

<Story name="Unread" args={{ readFilter: "unread" }} />

<Story name="No notifications" args={{ readFilter: "inbox", hasNotifications: false }} />
