<script module lang="ts">
	export interface Person {
		did?: string;
		handle?: string;
	}
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { ResolvedPathname } from "$app/types";
	import TicketStatePill from "$lib/components/repo/tickets/TicketStatePill.svelte";
	import User from "$lib/components/ui/User.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		isPull?: boolean;
		state: "open" | "closed" | "completed";
		authorHandle?: string;
		authorDid: string;
		createdAt: string;
		targetBranch?: string;
		targetBranchHref?: ResolvedPathname;
		assignee?: Person;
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
		targetBranchHref,
		assignee,
		openedBy = false,
		extraInfo
	}: Props = $props();

	const assignedToAuthor = $derived(assignee?.did !== undefined && assignee.did === authorDid);
</script>

{#snippet person(who: Person)}
	{#if who.did}
		<ProfilePopover identifier={who.did}>
			<User handle={who.handle} did={who.did} link vouchBadge={who.did === authorDid} />
		</ProfilePopover>
	{:else}
		<User handle={who.handle} link />
	{/if}
{/snippet}

<div class="flex flex-wrap items-center gap-x-xs gap-y-1.5 text-foreground-muted">
	<TicketStatePill {isPull} {state} />

	<span class="ml-2xs flex items-center gap-1.5">
		{#if openedBy}
			{assignee && assignedToAuthor ? "opened by and assigned to" : "opened by"}
		{/if}
		{@render person({ did: authorDid, handle: authorHandle })}
	</span>

	{#if assignee && !assignedToAuthor}
		<Separator variant="dot" />
		<span class="flex items-center gap-1.5">
			assigned to
			{@render person(assignee)}
		</span>
	{/if}

	<Separator variant="dot" />
	<TimeAgo value={createdAt} />

	{#if targetBranch}
		<Separator variant="dot" />
		<span class="ml-2xs">
			targeting
			{#if targetBranchHref}
				<Link href={targetBranchHref} variant="inherit"><Tag>{targetBranch}</Tag></Link>
			{:else}
				<Tag>{targetBranch}</Tag>
			{/if}
		</span>
	{/if}

	{#if extraInfo}
		{@render extraInfo()}
	{/if}
</div>
