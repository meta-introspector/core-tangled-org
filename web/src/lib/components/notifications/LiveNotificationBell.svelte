<script lang="ts">
	import { setContext, untrack } from "svelte";
	import NotificationBell from "#lib/components/notifications/NotificationBell.svelte";
	import type { NotificationSummary } from "#lib/components/notifications/types.ts";
	import { NOTIFICATIONS_KEY, type Notifications } from "#lib/notifications.svelte.ts";

	interface Props {
		initial: NotificationSummary[];
		incoming: NotificationSummary;
		latency: number;
	}

	let { initial, incoming, latency }: Props = $props();

	let rows = $state<NotificationSummary[]>(
		untrack(() => initial.map((row) => ({ ...row, read: false })))
	);

	const delay = () => new Promise((resolve) => setTimeout(resolve, latency));

	const notifications: Notifications = {
		get unread() {
			return rows.filter((row) => !row.read).length;
		},
		overlay: (list) =>
			list.map((row) => rows.find((current) => current.uri === row.uri) ?? row),
		list: async (query = {}) => {
			await delay();
			const matching = rows.filter((row) => query.read !== "unread" || !row.read);
			return query.limit === undefined ? matching : matching.slice(0, query.limit);
		},
		setRead: async (uri, read) => {
			rows = rows.map((row) => (row.uri === uri ? { ...row, read } : row));
		},
		markAllRead: async () => {
			rows = rows.map((row) => ({ ...row, read: true }));
		},
		markEntityVisited: async () => {},
		watch: () => () => {},
		start: () => () => {}
	};

	setContext(NOTIFICATIONS_KEY, notifications);

	const receive = () => {
		rows = [{ ...incoming, read: false }, ...rows];
	};
</script>

<button type="button" onclick={receive}>Receive a notification</button>
<NotificationBell />
