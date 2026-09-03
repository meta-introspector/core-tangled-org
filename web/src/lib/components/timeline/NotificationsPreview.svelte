<script lang="ts">
	import { browser } from "$app/environment";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Bell from "$icon/bell";
	import BellOff from "$icon/bell-off";
	import Inbox from "$icon/inbox";
	import { createLoad } from "$lib/action.svelte";
	import NotificationList from "$lib/components/notifications/NotificationList.svelte";
	import type { NotificationSummary } from "$lib/components/notifications/types";
	import {
		getNotifications,
		type Notifications,
		type NotificationsPreview as PreviewData
	} from "$lib/notifications.svelte";
	import PreviewCard from "$lib/components/timeline/PreviewCard.svelte";
	import PreviewEmpty from "$lib/components/timeline/PreviewEmpty.svelte";
	import timelineNotificationspreviewSkeletonFixture from "$lib/bones/timeline-notificationspreview--skeleton-fixture.bones.json";
	import Bones from "$lib/components/ui/Bones.svelte";

	const PREVIEW_LIMIT = 5;

	let {
		signedIn = false,
		notifications: fixtures
	}: {
		signedIn?: boolean;
		notifications?: NotificationSummary[] | Promise<NotificationSummary[]>;
	} = $props();

	const context = getNotifications() as Notifications | undefined;
	const path = "/notifications";

	const fixturePreview = $derived.by(() => {
		if (!fixtures) return undefined;
		if (fixtures instanceof Promise) return fixtures;
		return {
			notifications: fixtures,
			totalUnread: fixtures.filter((n) => !n.read).length
		};
	});

	// Use createLoad to reactively fetch preview in browser
	const previewLoad = createLoad(async (): Promise<PreviewData | null> => {
		if (!browser || !signedIn || !context) return null;
		return await context.preview(PREVIEW_LIMIT);
	});

	const loading = $derived(
		signedIn &&
			fixtures === undefined &&
			(previewLoad.loading || previewLoad.data === undefined)
	);
</script>

{#snippet content(items: NotificationSummary[], totalUnread: number | null)}
	{#if items.length > 0}
		<NotificationList notifications={items} border={false} grouped={false} />
	{:else if totalUnread === 0}
		<PreviewEmpty icon={Inbox}>
			<p>All caught up!</p>
		</PreviewEmpty>
	{:else}
		<PreviewEmpty icon={Bell}>
			<a href={resolve(path as "/")}>Open your inbox</a>
		</PreviewEmpty>
	{/if}
{/snippet}

<PreviewCard title="Notifications" icon={Bell} href={path}>
	{#snippet action()}
		<a
			href={resolve(path as "/")}
			class="flex items-center gap-1 pr-4 typography-paragraph-small text-foreground-subtle no-underline hover:no-underline"
		>
			View all
			<ArrowRight class="size-3.5" aria-hidden="true" />
		</a>
	{/snippet}

	{#if !signedIn}
		<PreviewEmpty icon={BellOff}>
			<a href={resolve("/login" as "/")}>Log in</a> to view your inbox
		</PreviewEmpty>
	{:else if loading}
		<Bones capture={timelineNotificationspreviewSkeletonFixture} />
	{:else if fixturePreview}
		{#if fixturePreview instanceof Promise}
			{#await fixturePreview}
				<Bones capture={timelineNotificationspreviewSkeletonFixture} />
			{:then resolved}
				{@render content(resolved, null)}
			{/await}
		{:else}
			{@render content(fixturePreview.notifications, fixturePreview.totalUnread)}
		{/if}
	{:else if previewLoad.data}
		{@render content(previewLoad.data.notifications, previewLoad.data.totalUnread)}
	{:else}
		<PreviewEmpty icon={Bell}>
			<a href={resolve(path as "/")}>Open your inbox</a>
		</PreviewEmpty>
	{/if}
</PreviewCard>
