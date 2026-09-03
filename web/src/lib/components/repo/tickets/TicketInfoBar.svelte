<script lang="ts">
	import type { Snippet } from "svelte";
	import TicketStatePill from "$lib/components/repo/tickets/TicketStatePill.svelte";
	import User from "$lib/components/ui/User.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		isPull?: boolean;
		state: "open" | "closed" | "merged";
		authorHandle?: string;
		authorDid: string;
		createdAt: string;
		targetBranch?: string;
		openedBy?: boolean;
		extraInfo?: Snippet;
	}

	let {
		isPull = false,
		state,
		authorHandle,
		authorDid,
		createdAt,
		targetBranch,
		openedBy = false,
		extraInfo
	}: Props = $props();
</script>

<div class="flex flex-wrap items-center gap-x-1 gap-y-1.5 text-foreground-muted">
	<TicketStatePill {isPull} {state} />

	<span class="ml-1 flex items-center gap-1">
		{#if openedBy}
			opened by
		{/if}
		<ProfilePopover did={authorDid}>
			<User handle={authorHandle} did={authorDid} link />
		</ProfilePopover>
	</span>

	<Separator variant="dot" />
	<TimeAgo value={createdAt} />

	{#if targetBranch}
		<span class="ml-1">
			targeting <Tag>{targetBranch}</Tag>
		</span>
	{/if}

	{#if extraInfo}
		{@render extraInfo()}
	{/if}
</div>
