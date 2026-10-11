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
		stacked?: boolean;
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
		stacked = false,
		extraInfo
	}: Props = $props();

	const row = $derived(
		stacked ? "contents" : "flex flex-wrap items-center gap-x-xs gap-y-1.5 sm:contents"
	);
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

{#snippet branch(name: string)}
	{#if targetBranchHref}
		<Link href={targetBranchHref} variant="inherit"
			><Tag data-testid="targetBranchTag" data-branch={name}>{name}</Tag></Link
		>
	{:else}
		<Tag data-testid="targetBranchTag" data-branch={name}>{name}</Tag>
	{/if}
{/snippet}

<div
	class="flex flex-wrap items-center gap-x-xs gap-y-1.5 text-foreground-muted max-sm:flex-col max-sm:items-start max-sm:gap-y-sm"
>
	<span class={row}>
		{#if stacked}
			<span class="flex flex-wrap items-center gap-x-xs gap-y-1.5 sm:contents">
				<TicketStatePill {isPull} {state} />
				<span class="ml-2xs flex flex-wrap items-center gap-x-xs sm:hidden">
					{#if targetBranch}
						{@render branch(targetBranch)}
						<Separator variant="dot" />
					{/if}
					<TimeAgo value={createdAt} />
				</span>
			</span>
		{:else}
			<TicketStatePill {isPull} {state} />
		{/if}

		<span class={["ml-2xs flex flex-wrap items-center gap-1.5", stacked && "max-sm:ml-0"]}>
			{#if openedBy}
				<span class="whitespace-nowrap">
					{assignee && assignedToAuthor ? "opened by and assigned to" : "opened by"}
				</span>
			{/if}
			{@render person({ did: authorDid, handle: authorHandle })}
		</span>
	</span>

	{#if assignee && !assignedToAuthor}
		<Separator variant="dot" class="max-sm:hidden" />
		<span
			data-testid="assignee"
			data-handle={assignee.handle}
			class="flex flex-wrap items-center gap-1.5"
		>
			<span class="whitespace-nowrap">assigned to</span>
			{@render person(assignee)}
		</span>
	{/if}

	<span class={row}>
		<Separator variant="dot" class="max-sm:hidden" />
		<TimeAgo value={createdAt} class={stacked ? "max-sm:hidden" : undefined} />

		{#if targetBranch}
			<Separator variant="dot" class={stacked ? "max-sm:hidden" : undefined} />
			<span class={["ml-2xs", stacked && "max-sm:hidden"]}>
				targeting
				{@render branch(targetBranch)}
			</span>
		{/if}

		{#if extraInfo}
			{@render extraInfo()}
		{/if}
	</span>
</div>
