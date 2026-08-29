<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { notifications as mockNotifications } from "$lib/components/notifications/mock";
	import NotificationsPreview from "./NotificationsPreview.svelte";

	const { Story } = defineMeta({
		title: "Timeline/NotificationsPreview",
		component: NotificationsPreview,
		tags: ["autodocs"],
		args: { signedIn: true }
	});
</script>

<Story name="Preview" args={{ notifications: mockNotifications.slice(0, 3) }} />

<Story
	name="Caught up"
	args={{
		notifications: mockNotifications.slice(0, 2).map((n) => ({ ...n, read: true }))
	}}
/>

<!-- the count has not arrived yet, so the card must not claim an empty inbox -->
<Story name="Unknown" args={{ signedIn: true }} />

<Story name="LoggedOut" args={{ signedIn: false }} />
