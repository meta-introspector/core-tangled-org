<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import Ban from "$icon/ban";
	import CircleCheck from "$icon/circle-check";
	import CircleDot from "$icon/circle-dot";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Pencil from "$icon/pencil";
	import TagIcon from "$icon/tag";
	import UserMinus from "$icon/user-minus";
	import UserPlus from "$icon/user-plus";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import type { EventPerson, TicketEvent } from "#lib/components/repo/tickets/ticketEvents.ts";
	import Link from "#lib/components/ui/Link.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import User from "#lib/components/ui/User.svelte";

	interface Props {
		event: TicketEvent;
	}

	let { event }: Props = $props();

	const icons = {
		labeled: TagIcon,
		assigned: UserPlus,
		unassigned: UserMinus,
		renamed: Pencil,
		closed: Ban,
		completed: CircleCheck,
		reopened: CircleDot,
		linked: GitPullRequest,
		referenced: GitCommitHorizontal
	};

	const Icon = $derived(icons[event.kind]);
</script>

{#snippet person(who: EventPerson)}
	<ProfilePopover identifier={who.did}>
		<User handle={who.handle} did={who.did} size="regular" link />
	</ProfilePopover>
{/snippet}

{#snippet time()}
	<span class="text-foreground-subtle">· <TimeAgo value={event.createdAt} /></span>
{/snippet}

{#snippet tags(names: string[])}
	{#each names as name (name)}
		<Tag>{name}</Tag>
	{/each}
{/snippet}

<div class="relative flex items-center gap-xs px-sm py-xs">
	<div aria-hidden="true" class="absolute inset-y-0 left-6 w-px bg-border-default"></div>
	<div
		class="relative flex size-6.5 shrink-0 items-center justify-center rounded-full bg-background-canvas"
	>
		<Icon class="size-3.5 text-foreground-subtle" aria-hidden="true" />
	</div>
	<div
		class="flex min-w-0 flex-1 flex-wrap items-center gap-2xs py-2xs typography-paragraph-regular text-foreground-muted"
	>
		{@render person(event.actor)}
		{#if event.kind === "labeled"}
			{#if event.added.length}
				<span>added</span>
				{@render tags(event.added)}
			{/if}
			{#if event.removed.length}
				<span>{event.added.length ? "and removed" : "removed"}</span>
				{@render tags(event.removed)}
			{/if}
		{:else if event.kind === "assigned" || event.kind === "unassigned"}
			<span>{event.kind}</span>
			{@render person(event.assignee)}
		{:else if event.kind === "renamed"}
			<span>changed the title</span>
			<span class="flex min-w-0 basis-full flex-wrap items-center gap-2xs">
				<del>{event.from}</del>
				<span>to</span>
				<ins class="font-medium text-foreground-default no-underline">{event.to}</ins>
				{@render time()}
			</span>
		{:else if event.kind === "closed"}
			<span>closed this issue</span>
		{:else if event.kind === "completed"}
			<span>closed this as completed</span>
		{:else if event.kind === "reopened"}
			<span>reopened this issue</span>
		{:else if event.kind === "linked"}
			<span>linked a pull request</span>
			<Link href={event.pull.href as ResolvedPathname} variant="inherit" class="gap-2xs">
				<span class="font-medium text-foreground-default">#{event.pull.number}</span>
				<span>{event.pull.title}</span>
			</Link>
		{:else if event.kind === "referenced"}
			<span>referenced this issue in</span>
			<Link href={event.commit.href as ResolvedPathname} variant="inherit">
				<Tag color="inset">{event.commit.sha}</Tag>
			</Link>
		{/if}
		{#if event.kind !== "renamed"}
			{@render time()}
		{/if}
	</div>
</div>
