<script lang="ts">
	import { untrack } from "svelte";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Bell from "$icon/bell";
	import CheckCheck from "$icon/check-check";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import { formatCount } from "#lib/format.ts";
	import {
		createFixtureNotifications,
		getNotifications,
		retainRows,
		type Notifications
	} from "#lib/notifications.svelte.ts";
	import notificationsPanelRowSkeletonFixture from "#lib/bones/notifications-notificationlist--panel-row-skeleton-fixture.bones.json";
	import type { NotificationSummary } from "#lib/components/notifications/types.ts";

	interface Props {
		/** optional fixture override for storybook; omitted → loads from deliberi */
		notifications?: NotificationSummary[];
	}

	let { notifications: fixtures }: Props = $props();

	const shared: Notifications = untrack(() =>
		fixtures
			? createFixtureNotifications(fixtures)
			: (getNotifications() ?? createFixtureNotifications([]))
	);

	const PREVIEW_LIMIT = 5;

	let rows = $state<NotificationSummary[]>([]);
	let loading = $state(false);
	let panelModule: Promise<
		typeof import("#lib/components/notifications/NotificationList.svelte")
	> | null = null;
	let panel = $state.raw<Promise<
		typeof import("#lib/components/notifications/NotificationList.svelte") | null
	> | null>(null);
	let session = 0;
	let stop: (() => void) | undefined;
	let warmedAt: number | undefined;

	const visible = $derived(shared.overlay(rows).slice(0, PREVIEW_LIMIT));
	const badge = $derived(shared.unread > 99 ? "99+" : String(shared.unread));
	const loadingRows = $derived(Math.min(shared.unread, PREVIEW_LIMIT));
	const remaining = $derived(Math.max(0, shared.unread - visible.length));

	const refresh = async (id: number) => {
		const incoming = await shared.list({ limit: PREVIEW_LIMIT }).catch(() => undefined);
		if (!incoming || id !== session) return;
		rows = retainRows(
			rows,
			incoming.filter((row) => !row.read)
		);
	};

	const openPanel = () => {
		panelModule ??= import("#lib/components/notifications/NotificationList.svelte").catch(
			(cause) => {
				panelModule = null;
				throw cause;
			}
		);
		panel = panelModule.catch(() => null);
		const id = ++session;
		loading = true;
		stop = shared.watch(() => refresh(id));
		void shared
			.list({ read: "unread", limit: PREVIEW_LIMIT })
			.then((incoming) => {
				if (id === session) rows = incoming;
			})
			.catch(() => {})
			.finally(() => {
				if (id === session) loading = false;
			});
	};

	const closePanel = () => {
		panel = null;
		session++;
		stop?.();
		stop = undefined;
		rows = visible.filter((row) => !row.read);
		loading = false;
		warmedAt = shared.unread;
	};

	$effect(() => {
		const unread = shared.unread;
		if (panel || warmedAt === undefined || unread === warmedAt) return;
		warmedAt = unread;
		const id = session;
		void untrack(() => shared.list({ read: "unread", limit: PREVIEW_LIMIT }))
			.then((incoming) => {
				if (id === session) rows = incoming;
			})
			.catch(() => {});
	});

	const dismiss = (event: MouseEvent & { currentTarget: Element }) => {
		const popover = event.currentTarget.closest("[popover]");
		if (popover instanceof HTMLElement) popover.hidePopover();
	};
</script>

{#snippet count()}
	{#if shared.unread > 0}
		<span
			data-testid="unreadCount"
			data-count={shared.unread}
			class="pointer-events-none absolute -right-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-background-info-emphasis px-2xs typography-paragraph-mini text-foreground-on-emphasis"
			aria-hidden="true"
		>
			{badge}
		</span>
	{/if}
{/snippet}

<div class="relative flex md:hidden">
	<Button
		variant="ghost"
		size="small"
		href={resolve("/notifications")}
		icon={Bell}
		aria-label="Notifications, {shared.unread} unread"
	/>
	{@render count()}
</div>

<div class="relative hidden md:flex">
	<Dropdown
		square
		id="notifications-menu"
		group="topbar"
		variant="button"
		buttonVariant="ghost"
		size="small"
		align="right"
		label="Notifications, {shared.unread} unread"
		menuClass="w-[36rem] divide-y divide-border-default p-0 [--panel-border:0px]"
		onOpenChange={(open) => (open ? openPanel() : closePanel())}
	>
		{#snippet trigger()}
			<Bell class={buttonIcon({ size: "regular" })} aria-hidden="true" />
		{/snippet}

		{#if panel}
			{#snippet skeleton()}
				<div class="p-2xs">
					<Bones
						capture={notificationsPanelRowSkeletonFixture}
						repeat={loadingRows || 1}
					/>
				</div>
			{/snippet}
			{#await panel}
				{@render skeleton()}
			{:then list}
				{#if !list}
					<p class="p-xs text-foreground-muted">Could not load notifications.</p>
				{:else if loading && visible.length === 0 && loadingRows > 0}
					{@render skeleton()}
				{:else}
					<list.default
						notifications={visible}
						readFilter="unread"
						border={false}
						onToggleRead={shared.setRead}
					/>
				{/if}
			{/await}
		{/if}

		<div class="flex items-center justify-between gap-xs p-xs">
			{#if shared.unread > 0}
				<Button
					variant="ghost"
					icon={CheckCheck}
					onclick={() => shared.markAllRead()}
					aria-label="Mark all read"
				>
					Mark all read
				</Button>
			{:else}
				<span aria-hidden="true"></span>
			{/if}

			<Button
				variant="ghost"
				icon={ArrowRight}
				iconSide="right"
				href={resolve("/notifications")}
				onclick={dismiss}
			>
				{#if remaining > 0}
					View {formatCount(remaining)} more
				{:else}
					View all
				{/if}
			</Button>
		</div>
	</Dropdown>

	{@render count()}
</div>
