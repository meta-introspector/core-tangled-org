<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import { notifications as mockNotifications } from "#lib/components/notifications/mock.ts";
	import NotificationsPreview from "#lib/components/timeline/NotificationsPreview.svelte";
	import NotificationList from "#lib/components/notifications/NotificationList.svelte";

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
	args={{ notifications: [] }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(await canvas.findByText("All caught up!")).toBeInTheDocument();
	}}
/>

<!-- the count has not arrived yet, so the card must not claim an empty inbox -->
<Story name="Unknown" args={{ signedIn: true }} />

<Story name="LoggedOut" args={{ signedIn: false }} />

<Story
	name="Skeleton fixture"
	args={{ signedIn: true, notifications: mockNotifications.slice(0, 3) }}
	parameters={{
		bones: {
			class: "w-full max-w-100 [&_a::after]:hidden [&_[data-notification]>svg]:rounded-full"
		}
	}}
>
	{#snippet template()}
		<NotificationList notifications={mockNotifications.slice(0, 3)} border={false} />
	{/snippet}
</Story>

<Story name="Loading" args={{ signedIn: true, notifications: new Promise(() => {}) }} />
