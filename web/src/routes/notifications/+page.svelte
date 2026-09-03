<script lang="ts">
	import { createBobbinClient } from "$lib/api/client";
	import { createDeliberiClient } from "$lib/api/deliberi";
	import {
		hydrateNotifications,
		listNotifications,
		markAllNotificationsRead,
		updateNotificationSeen
	} from "$lib/api/notifications";
	import NotificationList from "$lib/components/notifications/NotificationList.svelte";
	import NotificationToolbar from "$lib/components/notifications/NotificationToolbar.svelte";
	import { notificationCategory } from "$lib/components/notifications/notification";
	import type { NotificationSummary } from "$lib/components/notifications/types";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createLoad } from "$lib/action.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();

	// local read-state overrides keyed by notification uri so toggling a row
	// restyles it in place instead of dropping it out of the list. the server
	// call fires optimistically and a reload re-derives the canonical set.
	let overrides = $state<Record<string, boolean>>({});

	const loaded = createLoad(async () => {
		const did = auth.currentDid;
		if (!did) return [];

		const agent = auth.agent ?? (await auth.agentFor(did));
		const deliberiUrl = data.deliberiUrl;
		const bobbinUrl = data.bobbinUrl;
		if (!agent || !deliberiUrl || !bobbinUrl) return [];

		const deliberi = createDeliberiClient({ deliberiUrl, agent });
		const bobbin = createBobbinClient({ serviceUrl: bobbinUrl });

		const result = await listNotifications(deliberi, {
			read: data.readFilter,
			category: data.categoryFilter === "all" ? undefined : data.categoryFilter
		});
		return hydrateNotifications(bobbin, result.notifications);
	});

	const loading = $derived(loaded.loading || !loaded.data);

	const all = $derived(
		(loaded.data ?? []).map((n) => (n.uri in overrides ? { ...n, read: overrides[n.uri] } : n))
	);

	const unreadOnLoad = $derived(
		new Set((loaded.data ?? []).filter((n) => !n.read).map((n) => n.uri))
	);

	const visible = $derived(
		data.readFilter === "unread" ? all.filter((n) => unreadOnLoad.has(n.uri)) : all
	);

	const work = $derived(visible.filter((n) => notificationCategory(n.type) === "work"));
	const social = $derived(visible.filter((n) => notificationCategory(n.type) === "social"));

	const mobile = $derived(
		data.categoryFilter === "all"
			? visible
			: visible.filter((n) => notificationCategory(n.type) === data.categoryFilter)
	);

	const unread = (list: NotificationSummary[]) => list.filter((n) => !n.read).length;
	const workUnread = $derived(unread(all.filter((n) => notificationCategory(n.type) === "work")));
	const socialUnread = $derived(
		unread(all.filter((n) => notificationCategory(n.type) === "social"))
	);

	const showSocial = $derived(data.readFilter !== "unread" || social.length > 0);

	const toggleRead = async (uri: string, read: boolean) => {
		overrides = { ...overrides, [uri]: read };
		const agent = auth.agent;
		if (!agent || !data.deliberiUrl) return;
		const deliberi = createDeliberiClient({ deliberiUrl: data.deliberiUrl, agent });
		await updateNotificationSeen(deliberi, { uri, read }).catch(() => {});
	};

	const markAllRead = async () => {
		const next: Record<string, boolean> = {};
		for (const n of visible) next[n.uri] = true;
		overrides = { ...overrides, ...next };
		const agent = auth.agent;
		if (!agent || !data.deliberiUrl) return;
		const deliberi = createDeliberiClient({ deliberiUrl: data.deliberiUrl, agent });
		await markAllNotificationsRead(deliberi).catch(() => {});
	};
</script>

<svelte:head>
	<title>Notifications &middot; Tangled</title>
</svelte:head>

<section class="mx-auto flex w-full max-w-5xl flex-col gap-4 px-2 py-8 md:px-4">
	<h1 class="flex items-center gap-2 typography-heading-3">Notifications</h1>

	<NotificationToolbar
		readFilter={data.readFilter}
		hasNotifications={loading ? false : visible.length > 0}
		onMarkAllRead={markAllRead}
	/>

	<ErrorAlert label={loaded.error} />

	<div class="md:hidden">
		<NotificationList
			{loading}
			notifications={mobile}
			readFilter={data.readFilter}
			onToggleRead={toggleRead}
		/>
	</div>

	<div class="hidden md:grid md:gap-6 {showSocial ? 'md:grid-cols-2' : 'md:grid-cols-1'}">
		<NotificationList
			{loading}
			notifications={work}
			title="work"
			unreadCount={workUnread}
			readFilter={data.readFilter}
			onToggleRead={toggleRead}
		/>
		{#if showSocial}
			<NotificationList
				{loading}
				notifications={social}
				title="social"
				unreadCount={socialUnread}
				readFilter={data.readFilter}
				onToggleRead={toggleRead}
			/>
		{/if}
	</div>
</section>
