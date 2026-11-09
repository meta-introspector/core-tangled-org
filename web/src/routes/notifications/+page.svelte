<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import NotificationList from "#lib/components/notifications/NotificationList.svelte";
	import NotificationToolbar from "#lib/components/notifications/NotificationToolbar.svelte";
	import { notificationCategory } from "#lib/components/notifications/notification.ts";
	import type {
		CategoryFilter,
		NotificationSummary,
		ReadFilter
	} from "#lib/components/notifications/types.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import { createAction } from "#lib/action.svelte.ts";
	import { getNotifications } from "#lib/notifications.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const shared = getNotifications();
	const auth = getAuth();

	const loaded = createAction((read: ReadFilter, category: CategoryFilter) =>
		shared.list({ read, category })
	);

	// a filter change reloads behind the rows already on screen; only the first load
	// and a switch to another account show the skeleton
	let shownFor: string | null | undefined;
	$effect(() => {
		const read = data.readFilter;
		const category = data.categoryFilter;
		const did = auth.currentDid;
		void (shownFor === did ? loaded.refresh(read, category) : loaded.run(read, category));
		shownFor = did;
	});

	const loading = $derived(loaded.loading || !loaded.data);

	const all = $derived(shared.overlay(loaded.data ?? []));

	// rows keep their slot after being read so the unread filter does not yank
	// them out from under the cursor
	const unreadOnLoad = $derived(
		new Set((loaded.data ?? []).filter((n) => !n.read).map((n) => n.uri))
	);

	const visible = $derived(
		data.readFilter === "unread" ? all.filter((n) => unreadOnLoad.has(n.uri)) : all
	);

	const ofCategory = (list: NotificationSummary[], category: "work" | "social") =>
		list.filter((n) => notificationCategory(n.type) === category);
	const unread = (list: NotificationSummary[]) => list.filter((n) => !n.read).length;

	const work = $derived(ofCategory(visible, "work"));
	const social = $derived(ofCategory(visible, "social"));

	const mobile = $derived(
		data.categoryFilter === "all" ? visible : ofCategory(visible, data.categoryFilter)
	);

	const showWork = $derived(work.length > 0);
	const showSocial = $derived(social.length > 0);
	const showBoth = $derived(showWork && showSocial);
</script>

<Meta noindex title="Notifications" />

<section class="mx-auto flex w-full max-w-page flex-col gap-md px-xs py-2xl md:px-md">
	<h1 class="flex items-center gap-xs typography-heading-3">Notifications</h1>

	<NotificationToolbar
		readFilter={data.readFilter}
		hasNotifications={loading ? false : visible.length > 0}
		onMarkAllRead={shared.markAllRead}
	/>

	<ErrorAlert label={loaded.error} />

	<div class="md:hidden">
		<NotificationList
			{loading}
			notifications={mobile}
			readFilter={data.readFilter}
			onToggleRead={shared.setRead}
		/>
	</div>

	<!-- an empty category drops its column and the other takes the width untitled;
	     with both empty one list shows the empty state -->
	<div class="hidden md:grid md:gap-xl {showBoth ? 'md:grid-cols-2' : 'md:grid-cols-1'}">
		{#if showWork || !showSocial}
			<NotificationList
				{loading}
				notifications={work}
				title={showBoth ? "work" : undefined}
				unreadCount={showBoth ? unread(ofCategory(all, "work")) : 0}
				readFilter={data.readFilter}
				onToggleRead={shared.setRead}
			/>
		{/if}
		{#if showSocial}
			<NotificationList
				{loading}
				notifications={social}
				title={showBoth ? "social" : undefined}
				unreadCount={showBoth ? unread(ofCategory(all, "social")) : 0}
				readFilter={data.readFilter}
				onToggleRead={shared.setRead}
			/>
		{/if}
	</div>
</section>
