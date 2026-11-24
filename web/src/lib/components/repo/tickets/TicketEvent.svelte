<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import Ban from "$icon/ban";
	import CircleCheck from "$icon/circle-check";
	import CircleDot from "$icon/circle-dot";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitMerge from "$icon/git-merge";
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
		subject?: "issue" | "pull";
		variant?: "thread" | "discussion";
		active?: boolean;
		last?: boolean;
	}

	let {
		event,
		subject = "issue",
		variant = "thread",
		active = true,
		last = false
	}: Props = $props();

	const noun = $derived(subject === "pull" ? "pull request" : "issue");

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

	const Icon = $derived(
		event.kind === "completed" && subject === "pull" ? GitMerge : icons[event.kind]
	);
</script>

{#snippet person(who: EventPerson)}
	<ProfilePopover identifier={who.did} class="align-top">
		<User
			handle={who.handle}
			did={who.did}
			size="regular"
			link
			avatarClass="hidden @sm:flex"
			class={active ? undefined : "text-foreground-subtle"}
		/>
	</ProfilePopover>
{/snippet}

{#snippet tags(names: string[])}
	{#each names as name, index (name)}
		<Tag class={index ? "ms-2xs align-top" : "align-top"}>{name}</Tag>
	{/each}
{/snippet}

<div
	class={[
		"group/event @container relative my-md flex items-center gap-xs",
		variant === "thread" ? "px-sm" : "px-xs first:mt-0"
	]}
>
	{#if variant === "thread"}
		<div
			aria-hidden="true"
			class={[
				"absolute -inset-y-md left-6 w-px group-last/event:bottom-0",
				last
					? "bg-linear-to-b from-border-default from-50% to-transparent"
					: "bg-border-default"
			]}
		></div>
	{/if}
	<div
		class="relative flex size-6.5 shrink-0 items-center justify-center rounded-full bg-background-canvas"
	>
		<Icon class="size-3.5 text-foreground-subtle" aria-hidden="true" />
	</div>
	<div
		class={[
			"min-w-0 flex-1 py-2xs typography-paragraph-regular",
			active ? "text-foreground-muted" : "text-foreground-subtle"
		]}
	>
		{@render person(event.actor)}
		{#if event.kind === "labeled"}
			{#if event.added.length}
				added {@render tags(event.added)}
			{/if}
			{#if event.removed.length}
				{event.added.length ? "and removed" : "removed"}
				{@render tags(event.removed)}
			{/if}
		{:else if event.kind === "assigned" || event.kind === "unassigned"}
			{event.kind}
			{@render person(event.assignee)}
		{:else if event.kind === "renamed"}
			changed the title<span class="@lg:block hidden"></span>
			<del class="@lg:inline hidden">{event.from}</del>
			to
			<ins
				class={[
					"font-medium no-underline",
					active ? "text-foreground-default" : "text-foreground-subtle"
				]}>{event.to}</ins
			>
		{:else if event.kind === "closed"}
			closed this {noun}
		{:else if event.kind === "completed"}
			{subject === "pull" ? "merged this pull request" : "closed this as completed"}
		{:else if event.kind === "reopened"}
			reopened this {noun}
		{:else if event.kind === "linked"}
			linked a pull request
			<Link href={event.pull.href as ResolvedPathname} variant="inherit" class="inline">
				<span class={["font-medium", active && "text-foreground-default"]}
					>#{event.pull.number}</span
				><span class="@lg:inline hidden"> {event.pull.title}</span>
			</Link>
		{:else if event.kind === "referenced"}
			referenced this {noun} in
			<Link href={event.commit.href as ResolvedPathname} variant="inherit" class="align-top">
				<Tag color="inset">{event.commit.sha}</Tag>
			</Link>
		{/if}
		<span class="whitespace-nowrap text-foreground-subtle"
			>· <TimeAgo value={event.createdAt} /></span
		>
	</div>
</div>
