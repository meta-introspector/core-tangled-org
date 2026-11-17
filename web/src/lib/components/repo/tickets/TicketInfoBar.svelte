<script module lang="ts">
	import type { ResolvedPathname } from "$app/types";

	export interface Person {
		did?: string;
		handle?: string;
	}

	export type PullSource =
		{ kind: "branch"; branch: string; href?: ResolvedPathname } | { kind: "patch" };
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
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
		source?: PullSource;
		assignees?: Person[];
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
		source,
		assignees = [],
		openedBy = false,
		stacked = false,
		compact = false,
		labels = [],
		extraInfo
	}: Props = $props();

	const row = $derived(
		compact ? "contents" : "flex flex-wrap items-center gap-x-xs gap-y-1.5 sm:contents"
	);
	const assignedToAuthor = $derived(assignees.some((person) => person.did === authorDid));
	const otherAssignees = $derived(assignees.filter((person) => person.did !== authorDid));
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

{#snippet linked(href: ResolvedPathname | undefined, tag: Snippet)}
	{#if href}
		<Link {href} variant="inherit" class="max-w-full min-w-0">{@render tag()}</Link>
	{:else}
		{@render tag()}
	{/if}
{/snippet}

{#snippet branches()}
	{#if targetBranch}
		<span class="inline-flex max-w-full min-w-0 items-center gap-1.5">
			targeting
			{#snippet tag()}
				<Tag
					data-testid="targetBranchTag"
					data-branch={targetBranch}
					truncate
					title={targetBranch}>{targetBranch}</Tag
				>
			{/snippet}
			{@render linked(targetBranchHref, tag)}
		</span>
	{/if}

	{#if source?.kind === "branch"}
		<span class="inline-flex max-w-full min-w-0 items-center gap-1.5">
			from
			{#snippet tag()}
				<Tag
					data-testid="sourceBranchTag"
					data-branch={source.branch}
					truncate
					title={source.branch}>{source.branch}</Tag
				>
			{/snippet}
			{@render linked(source.href, tag)}
		</span>
	{:else if source?.kind === "patch"}
		<span data-testid="sourcePatch" class="whitespace-nowrap">from a patch</span>
	{/if}
{/snippet}

{#if stacked}
	<div class="flex min-w-0 flex-col gap-y-sm sm:hidden">
		<div class="flex min-w-0 items-center gap-xs">
			<span class="flex shrink-0"><TicketStatePill {isPull} {state} /></span>
			<ProfilePopover identifier={authorDid} class="min-w-0">
				<User handle={authorHandle} did={authorDid} link vouchBadge class="max-w-full" />
			</ProfilePopover>
			<TimeAgo value={createdAt} class="shrink-0 whitespace-nowrap text-foreground-subtle" />
		</div>
		{#if targetBranch || source}
			<div
				class="flex min-w-0 flex-wrap items-center gap-x-xs gap-y-1.5 text-foreground-muted"
			>
				{@render branches()}
			</div>
		{/if}
	</div>
{/if}

<div
	class={[
		"flex flex-wrap items-center gap-x-xs gap-y-1.5 text-foreground-muted",
		compact
			? "max-sm:@min-[20rem]:flex-nowrap"
			: "max-sm:flex-col max-sm:items-start max-sm:gap-y-sm",
		stacked && "max-sm:hidden"
	]}
>
	<span class={row}>
		<span class="flex shrink-0"><TicketStatePill {isPull} {state} /></span>

		<span
			class={[
				"flex max-w-full min-w-0 items-center gap-1.5",
				compact
					? "sm:flex-wrap max-sm:@max-[20rem]:max-w-max max-sm:@max-[20rem]:grow max-sm:@max-[20rem]:basis-0"
					: "flex-wrap"
			]}
		>
			{#if openedBy}
				<span class="whitespace-nowrap">
					{assignedToAuthor ? "opened by and assigned to" : "opened by"}
				</span>
			{/if}
			{@render person({ did: authorDid, handle: authorHandle })}
		</span>
	</span>

	{#if otherAssignees.length > 0}
		<span
			data-testid="assignees"
			class="flex max-w-full min-w-0 flex-wrap items-center gap-1.5"
		>
			<span class="whitespace-nowrap">assigned to</span>
			{#each otherAssignees as assignee (assignee.did ?? assignee.handle)}
				{@render person(assignee)}
			{/each}
		</span>
	{/if}

	<span class={row}>
		{#if compact}<Separator variant="dot" class="shrink-0" />{/if}
		<TimeAgo value={createdAt} class="shrink-0 whitespace-nowrap" />

		{@render branches()}

		{#if extraInfo}
			{#if compact}<Separator variant="dot" class="shrink-0" />{/if}
			{@render extraInfo()}
		{/if}
	</span>

	{#if labels.length > 0}
		{#if compact}<Separator variant="dot" class="shrink-0 max-sm:@max-[20rem]:hidden" />{/if}
		<TicketLabels {labels} {compact} />
	{/if}
</div>
