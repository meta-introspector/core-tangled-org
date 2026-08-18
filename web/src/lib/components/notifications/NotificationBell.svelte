<script lang="ts">
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Bell from "$icon/bell";
	import Button from "$lib/components/ui/Button.svelte";
	import Dropdown from "$lib/components/ui/Dropdown.svelte";
	import { notifications as fixtures } from "./mock";
	import { notificationCategory } from "./notification";
	import NotificationList from "./NotificationList.svelte";
	import NotificationToolbar from "./NotificationToolbar.svelte";
	import type { CategoryFilter, NotificationSummary, ReadFilter } from "./types";

	interface Props {
		// same fixtures the /notifications page loads: the xrpc method returns
		// at-uris where these rows need a repo name, a number and a title.
		notifications?: NotificationSummary[];
	}

	let { notifications = fixtures }: Props = $props();

	// the appview preview serves five rows and sends the rest to the full page
	const PREVIEW_LIMIT = 5;

	let readFilter = $state<ReadFilter>("unread");
	let categoryFilter = $state<CategoryFilter>("all");

	// read state lives here while the dropdown runs on fixtures; a wired bell would
	// post org.tangled.temp.notification.updateSeen and refetch instead.
	let overrides = $state<Record<number, boolean>>({});

	const all = $derived(
		notifications.map((n) => (n.id in overrides ? { ...n, read: overrides[n.id] } : n))
	);

	// the badge counts everything unread, not the rows this filter shows
	const unreadCount = $derived(all.filter((n) => !n.read).length);
	const badge = $derived(unreadCount > 99 ? "99+" : String(unreadCount));

	// the unread tab filters on the data as it loaded, never on the local read
	// state, so toggling a row restyles it in place instead of dropping it out of
	// the list under the cursor.
	const unreadOnLoad = $derived(new Set(notifications.filter((n) => !n.read).map((n) => n.id)));

	const filtered = $derived(
		all
			.filter((n) => readFilter !== "unread" || unreadOnLoad.has(n.id))
			.filter(
				(n) => categoryFilter === "all" || notificationCategory(n.type) === categoryFilter
			)
	);

	const preview = $derived(filtered.slice(0, PREVIEW_LIMIT));

	const allRead = $derived(filtered.every((n) => n.read));

	const toggleRead = (id: number, read: boolean) => {
		overrides[id] = read;
	};

	const markAll = (read: boolean) => {
		for (const n of filtered) overrides[n.id] = read;
	};

	// the popover survives a client-side navigation unless something closes it
	const dismiss = (event: MouseEvent & { currentTarget: HTMLAnchorElement }) => {
		const popover = event.currentTarget.closest("[popover]");
		if (popover instanceof HTMLElement) popover.hidePopover();
	};

	const viewAll = $derived(
		resolve(
			(categoryFilter === "all"
				? `/notifications?read=${readFilter}`
				: `/notifications?read=${readFilter}&category=${categoryFilter}`) as "/"
		)
	);
</script>

{#snippet count()}
	{#if unreadCount > 0}
		<span
			class="pointer-events-none absolute top-0.5 right-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-background-info-emphasis px-1 typography-paragraph-mini text-foreground-on-emphasis"
			aria-hidden="true"
		>
			{badge}
		</span>
	{/if}
{/snippet}

<!-- the popover needs the room a phone does not have, so mobile goes to the page -->
<div class="relative flex md:hidden">
	<Button
		variant="ghost"
		size="small"
		href={resolve("/notifications")}
		icon={Bell}
		aria-label="Notifications, {unreadCount} unread"
	/>
	{@render count()}
</div>

<div class="relative hidden md:flex">
	<Dropdown
		id="notifications-menu"
		group="topbar"
		variant="button"
		buttonVariant="ghost"
		size="small"
		align="right"
		label="Notifications, {unreadCount} unread"
		menuClass="w-[36rem]"
	>
		{#snippet trigger()}
			<Bell class="size-4" aria-hidden="true" />
		{/snippet}

		<div class="p-2">
			<NotificationToolbar
				{readFilter}
				{categoryFilter}
				{allRead}
				preferences={false}
				onReadFilter={(filter) => (readFilter = filter)}
				onCategoryFilter={(filter) => (categoryFilter = filter)}
				onMarkAll={markAll}
			/>
		</div>

		<NotificationList
			notifications={preview}
			{readFilter}
			border={false}
			grouped={false}
			onToggleRead={toggleRead}
		/>

		<a
			href={viewAll}
			onclick={dismiss}
			class="flex items-center justify-end gap-1 p-2 typography-paragraph-small text-foreground-muted no-underline transition-colors hover:bg-background-subtle hover:text-foreground-default hover:no-underline md:px-4"
		>
			View all
			<ArrowRight class="size-4" aria-hidden="true" />
		</a>
	</Dropdown>

	{@render count()}
</div>
