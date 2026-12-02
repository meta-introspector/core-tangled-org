<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import NotificationBell from "#lib/components/notifications/NotificationBell.svelte";
	import LiveNotificationBell from "#lib/components/notifications/LiveNotificationBell.svelte";
	import { notifications } from "#lib/components/notifications/mock.ts";

	const read = notifications.map((n) => ({ ...n, read: true }));

	const many = Array.from({ length: 120 }, (_, index) => ({
		...notifications[index % notifications.length],
		id: index + 1,
		uri: `at://mock/notif/${index + 1}`,
		read: false
	}));

	const overflow = notifications.slice(0, 8).map((notification) => ({
		...notification,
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

<Story
	name="More than a preview's worth"
	args={{ notifications: overflow }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /notifications/i }));
		await waitFor(() => {
			expect(canvas.getByRole("link", { name: /view 3 more/i })).toBeVisible();
			expect(canvas.queryAllByTestId("notificationRow")).toHaveLength(5);
		});
	}}
/>

<Story
	name="Mark all read holds the rows until the panel closes"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const rows = () => canvas.queryAllByTestId("notificationRow");

		await userEvent.click(canvas.getByRole("button", { name: /notifications/i }));
		await waitFor(() => expect(rows().length).toBeGreaterThan(0));

		await userEvent.click(canvas.getByRole("button", { name: /mark all read/i }));
		await waitFor(() =>
			expect(canvas.queryByRole("button", { name: /mark all read/i })).toBeNull()
		);
		expect(rows().length).toBeGreaterThan(0);

		await userEvent.keyboard("{Escape}");
		await waitFor(() => expect(rows()).toHaveLength(0));

		await userEvent.click(canvas.getByRole("button", { name: /notifications/i }));
		await waitFor(() => expect(canvas.getByText(/all caught up/i)).toBeVisible());
		expect(rows()).toHaveLength(0);
	}}
/>

<Story
	name="Reopening after new notifications arrive shows them at once"
	asChild
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const bell = () => canvas.getByRole("button", { name: /notifications/i });
		const rows = () => canvas.queryAllByTestId("notificationRow");

		await userEvent.click(bell());
		await waitFor(() => expect(rows()).toHaveLength(2), { timeout: 3000 });
		await userEvent.click(bell());
		await waitFor(() => expect(rows()).toHaveLength(0));

		await userEvent.click(canvas.getByRole("button", { name: /receive a notification/i }));
		await new Promise((resolve) => setTimeout(resolve, 1500));

		await userEvent.click(bell());
		await waitFor(() => expect(rows()).toHaveLength(3), { timeout: 300 });
	}}
>
	<LiveNotificationBell
		initial={notifications.slice(0, 2)}
		incoming={{ ...notifications[2], uri: "at://mock/notif/arrived" }}
		latency={1000}
	/>
</Story>
