<script lang="ts">
	import NotificationList from "$lib/components/notifications/NotificationList.svelte";
	import NotificationToolbar from "$lib/components/notifications/NotificationToolbar.svelte";
	import { notificationCategory } from "$lib/components/notifications/notification";
	import type { NotificationSummary } from "$lib/components/notifications/types";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	// read state lives here while the page runs on fixtures; a wired page would
	// post org.tangled.temp.notification.updateSeen and reload instead.
	let overrides = $state<Record<number, boolean>>({});

	const all = $derived(
		data.notifications.map((n) => (n.id in overrides ? { ...n, read: overrides[n.id] } : n))
	);

	// the unread tab filters on the data as it loaded, never on the local read
	// state, so toggling a row restyles it in place instead of dropping it out of
	// the list under the cursor. the next load re-derives the set.
	const unreadOnLoad = $derived(
		new Set(data.notifications.filter((n) => !n.read).map((n) => n.id))
	);

	const visible = $derived(
		data.readFilter === "unread" ? all.filter((n) => unreadOnLoad.has(n.id)) : all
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

	// on the unread tab an empty social column is dead weight, so the work column
	// takes the full width instead
	const showSocial = $derived(data.readFilter !== "unread" || social.length > 0);

	const toggleRead = (id: number, read: boolean) => {
		overrides[id] = read;
	};

	// once everything is read the button offers the way back, so the action reads
	// as an undo rather than a dead control. both directions reach only the rows
	// this tab shows, so undoing on the unread tab cannot wake rows the inbox tab
	// holds.
	const allRead = $derived(visible.every((n) => n.read));

	const markAll = (read: boolean) => {
		for (const n of visible) overrides[n.id] = read;
	};
</script>

<svelte:head>
	<title>Notifications &middot; Tangled</title>
</svelte:head>

<section class="mx-auto flex w-full max-w-5xl flex-col gap-4 px-2 py-8 md:px-4">
	<h1 class="flex items-center gap-2 typography-heading-3">Notifications</h1>

	<NotificationToolbar readFilter={data.readFilter} {allRead} onMarkAll={markAll} />

	<div class="md:hidden">
		<NotificationList
			notifications={mobile}
			readFilter={data.readFilter}
			onToggleRead={toggleRead}
		/>
	</div>

	<div class="hidden md:grid md:gap-6 {showSocial ? 'md:grid-cols-2' : 'md:grid-cols-1'}">
		<NotificationList
			notifications={work}
			title="work"
			unreadCount={workUnread}
			readFilter={data.readFilter}
			onToggleRead={toggleRead}
		/>
		{#if showSocial}
			<NotificationList
				notifications={social}
				title="social"
				unreadCount={socialUnread}
				readFilter={data.readFilter}
				onToggleRead={toggleRead}
			/>
		{/if}
	</div>
</section>
