<script lang="ts">
	import { onDestroy, untrack } from "svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import NotificationList from "#lib/components/notifications/NotificationList.svelte";
	import NotificationToolbar from "#lib/components/notifications/NotificationToolbar.svelte";
	import { notificationCategory } from "#lib/components/notifications/notification.ts";
	import type { NotificationSummary } from "#lib/components/notifications/types.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import { createLoad } from "#lib/action.svelte.ts";
	import { getNotifications, retainRows } from "#lib/notifications.svelte.ts";
	import { focusQueue, getFocus } from "#lib/focus.svelte.ts";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const shared = getNotifications();
	const focus = getFocus();

	const loaded = createLoad(() =>
		shared.list({ read: data.readFilter, category: data.categoryFilter })
	);

	const stopPolling = shared.watch(() => loaded.run());
	onDestroy(stopPolling);

	let rows = $state<NotificationSummary[]>([]);
	let rowsFilter = data.readFilter;

	$effect(() => {
		const filter = data.readFilter;
		if (rowsFilter !== filter) {
			rowsFilter = filter;
			rows = [];
		}
		const incoming = loaded.data;
		if (!incoming || loaded.loading) return;
		rows =
			filter === "unread"
				? retainRows(
						untrack(() => rows),
						incoming
					)
				: incoming;
	});

	const loading = $derived(loaded.loading && rows.length === 0);

	const all = $derived(shared.overlay(rows));

	const ofCategory = (list: NotificationSummary[], category: "work" | "social") =>
		list.filter((n) => notificationCategory(n.type) === category);
	const unread = (list: NotificationSummary[]) => list.filter((n) => !n.read).length;

	const work = $derived(ofCategory(all, "work"));
	const social = $derived(ofCategory(all, "social"));

	const mobile = $derived(
		data.categoryFilter === "all" ? all : ofCategory(all, data.categoryFilter)
	);

	const showSocial = $derived(social.length > 0);

	const canFocus = $derived(!!focus && !focus.active && focusQueue(all).length > 1);

	const error = $derived(rows.length === 0 ? loaded.error : undefined);
</script>

<Meta noindex title="Notifications" />

<section class="mx-auto flex w-full max-w-page flex-col gap-md px-xs py-2xl md:px-md">
	<h1 class="flex items-center gap-xs typography-heading-3">Notifications</h1>

	<NotificationToolbar
		readFilter={data.readFilter}
		hasNotifications={shared.unread > 0}
		onMarkAllRead={shared.markAllRead}
		{canFocus}
		onFocus={focus?.begin}
	/>

	<ErrorAlert label={error} />

	<div class="md:hidden">
		<NotificationList
			{loading}
			notifications={mobile}
			readFilter={data.readFilter}
			onToggleRead={shared.setRead}
		/>
	</div>

	<div class="hidden md:grid md:gap-xl {showSocial ? 'md:grid-cols-2' : 'md:grid-cols-1'}">
		<NotificationList
			{loading}
			notifications={work}
			title={showSocial ? "work" : undefined}
			unreadCount={showSocial ? unread(ofCategory(all, "work")) : 0}
			readFilter={data.readFilter}
			onToggleRead={shared.setRead}
		/>
		{#if showSocial}
			<NotificationList
				{loading}
				notifications={social}
				title="social"
				unreadCount={unread(ofCategory(all, "social"))}
				readFilter={data.readFilter}
				onToggleRead={shared.setRead}
			/>
		{/if}
	</div>
</section>
