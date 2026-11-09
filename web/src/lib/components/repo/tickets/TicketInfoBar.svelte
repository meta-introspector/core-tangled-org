<script module lang="ts">
	export interface Person {
		did?: string;
		handle?: string;
	}

	// fork names the fork a cross-repo branch lives in
	export type PullSource = { kind: "branch"; branch: string; fork?: string } | { kind: "patch" };
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import TicketStatePill from "#lib/components/repo/tickets/TicketStatePill.svelte";
	import User from "#lib/components/ui/User.svelte";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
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
		source?: PullSource;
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
		source,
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

{#snippet branches()}
	{#if targetBranch}
		<span class="inline-flex max-w-full min-w-0 items-center gap-1.5">
			targeting
			<Tag
				data-testid="targetBranchTag"
				data-branch={targetBranch}
				truncate
				title={targetBranch}>{targetBranch}</Tag
			>
		</span>
	{/if}

	{#if source?.kind === "branch"}
		{@const shown = source.fork ? `${source.fork}:${source.branch}` : source.branch}
		<span class="inline-flex max-w-full min-w-0 items-center gap-1.5">
			from
			<Tag data-testid="sourceBranchTag" data-branch={shown} truncate title={shown}
				>{shown}</Tag
			>
			<!-- so people can check the branch out locally -->
			<Tooltip content="Copy branch name">
				<CopyButton value={source.branch} label="Copy branch name" class="-my-1 shrink-0" />
			</Tooltip>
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
