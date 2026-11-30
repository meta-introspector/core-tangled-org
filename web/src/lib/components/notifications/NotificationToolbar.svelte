<script lang="ts">
	import { resolve } from "$app/paths";
	import CheckDouble from "$icon/check-double";
	import Gear from "$icon/gear";
	import DotBadge from "$icon/dot-badge";
	import Inbox from "$icon/inbox";
	import Button from "#lib/components/ui/Button.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import type { ReadFilter } from "#lib/components/notifications/types.ts";

	interface Props {
		readFilter?: ReadFilter;
		hasNotifications?: boolean;
		preferences?: boolean;
		onReadFilter?: (filter: ReadFilter) => void;
		onMarkAllRead?: () => void;
	}

	let {
		readFilter = "inbox",
		hasNotifications = true,
		preferences = true,
		onReadFilter,
		onMarkAllRead
	}: Props = $props();

	const pageHref = (read: ReadFilter) => resolve(`/notifications?read=${read}` as "/");
</script>

{#snippet markAllReadLabel()}
	<span class="hidden sm:inline" aria-hidden="true">Mark all read</span>
{/snippet}

<div class="flex flex-wrap items-center justify-between gap-xs">
	<div class="flex flex-wrap items-center gap-xs">
		<SegmentedControl
			value={readFilter}
			href={onReadFilter ? undefined : (filter) => pageHref(filter)}
			label="Read state"
		>
			<Segment value="inbox" icon={Inbox} onclick={() => onReadFilter?.("inbox")}
				>Inbox</Segment
			>
			<Segment value="unread" icon={DotBadge} onclick={() => onReadFilter?.("unread")}
				>Unread</Segment
			>
		</SegmentedControl>

		{#if hasNotifications}
			<Button
				variant="ghost"
				icon={CheckDouble}
				onclick={() => onMarkAllRead?.()}
				aria-label="Mark all read"
				children={markAllReadLabel}
			/>
		{/if}
	</div>

	{#if preferences}
		<Button
			variant="ghost"
			icon={Gear}
			href={resolve("/settings/notifications" as "/")}
			aria-label="Preferences"
		>
			<span class="hidden md:inline" aria-hidden="true">Preferences</span>
		</Button>
	{/if}
</div>
