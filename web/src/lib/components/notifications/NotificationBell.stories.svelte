<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import NotificationBell from "#lib/components/notifications/NotificationBell.svelte";
	import { notifications } from "#lib/components/notifications/mock.ts";

	const read = notifications.map((n) => ({ ...n, read: true }));

	const many = Array.from({ length: 120 }, (_, index) => ({
		...notifications[index % notifications.length],
		id: index + 1,
		uri: `at://mock/notif/${index + 1}`,
		read: false
	}));

	const { Story } = defineMeta({
		title: "Notifications/NotificationBell",
		component: NotificationBell,
		tags: ["autodocs"],
		args: { notifications }
	});
</script>

<Story name="Default" />

<Story name="All read" args={{ notifications: read }} />

<Story name="Nothing to show" args={{ notifications: [] }} />

<Story name="Count over ninety-nine" args={{ notifications: many }} />

<Story
	name="Open preview"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /notifications/i }));
		await waitFor(() => expect(canvas.getByRole("link", { name: /view all/i })).toBeVisible());
	}}
/>
