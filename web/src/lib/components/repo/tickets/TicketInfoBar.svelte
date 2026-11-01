<script module lang="ts">
	export interface Person {
		did?: string;
		handle?: string;
	}
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { ResolvedPathname } from "$app/types";
	import TicketStatePill from "#lib/components/repo/tickets/TicketStatePill.svelte";
	import User from "#lib/components/ui/User.svelte";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import Link from "#lib/components/ui/Link.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import TicketLabels from "#lib/components/repo/tickets/TicketLabels.svelte";
	import type { Label } from "#lib/components/repo/LabelPanel.svelte";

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
		compact?: boolean;
		labels?: Label[];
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
		compact = false,
		labels = [],
		extraInfo
	}: Props = $props();

	const row = $derived(
		compact ? "contents" : "flex flex-wrap items-center gap-x-xs gap-y-1.5 sm:contents"
	);
	const assignedToAuthor = $derived(assignee?.did !== undefined && assignee.did === authorDid);
</script>

{#snippet person(who: Person)}
	{#if who.did}
		<ProfilePopover identifier={who.did} class="min-w-0">
			<User
				handle={who.handle}
				did={who.did}
				link
				vouchBadge={who.did === authorDid}
				class="max-w-full"
			/>
		</ProfilePopover>
	{:else}
		<User handle={who.handle} link class="max-w-full" />
	{/if}
{/snippet}

{#snippet branch(name: string)}
	{#if targetBranchHref}
		<Link href={targetBranchHref} variant="inherit" class="max-w-full min-w-0"
			><Tag data-testid="targetBranchTag" data-branch={name} truncate title={name}>{name}</Tag
			></Link
		>
	{:else}
		<Tag data-testid="targetBranchTag" data-branch={name} truncate title={name}>{name}</Tag>
	{/if}
{/snippet}

{#if stacked}
	<div class="flex min-w-0 items-center gap-xs sm:hidden">
		<span class="flex shrink-0"><TicketStatePill {isPull} {state} /></span>
		<ProfilePopover identifier={authorDid} class="min-w-0">
			<User handle={authorHandle} did={authorDid} link vouchBadge class="max-w-full" />
		</ProfilePopover>
		<TimeAgo value={createdAt} class="shrink-0 whitespace-nowrap text-foreground-subtle" />
	</div>
{/if}

<div
	class={[
		"flex flex-wrap items-center gap-x-xs gap-y-1.5 text-foreground-muted",
		compact ? "max-sm:flex-nowrap" : "max-sm:flex-col max-sm:items-start max-sm:gap-y-sm",
		stacked && "max-sm:hidden"
	]}
>
	<span class={row}>
		<span class="flex shrink-0"><TicketStatePill {isPull} {state} /></span>

		<span
			class={[
				"flex max-w-full min-w-0 items-center gap-1.5",
				compact ? "sm:flex-wrap" : "flex-wrap"
			]}
		>
			{#if openedBy}
				<span class="whitespace-nowrap">
					{assignee && assignedToAuthor ? "opened by and assigned to" : "opened by"}
				</span>
			{/if}
			{@render person({ did: authorDid, handle: authorHandle })}
		</span>
	</span>

	{#if assignee && !assignedToAuthor}
		<span
			data-testid="assignee"
			data-handle={assignee.handle}
			class="flex max-w-full min-w-0 flex-wrap items-center gap-1.5"
		>
			<span class="whitespace-nowrap">assigned to</span>
			{@render person(assignee)}
		</span>
	{/if}

	<span class={row}>
		{#if compact}<Separator variant="dot" class="shrink-0" />{/if}
		<TimeAgo value={createdAt} class="shrink-0 whitespace-nowrap" />

		{#if targetBranch}
			<span class="inline-flex max-w-full min-w-0 items-center gap-1.5">
				targeting
				{@render branch(targetBranch)}
			</span>
		{/if}

		{#if extraInfo}
			{#if compact}<Separator variant="dot" class="shrink-0" />{/if}
			{@render extraInfo()}
		{/if}
	</span>

	{#if labels.length > 0}
		{#if compact}<Separator variant="dot" class="shrink-0" />{/if}
		<TicketLabels {labels} {compact} />
	{/if}
</div>
