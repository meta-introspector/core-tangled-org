<script module lang="ts">
	export interface Person {
		did?: string;
		handle?: string;
	}
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { ResolvedPathname } from "$app/types";
	import Pencil from "$icon/pencil";
	import TicketStatePill from "$lib/components/repo/tickets/TicketStatePill.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Combobox from "$lib/components/ui/Combobox.svelte";
	import User from "$lib/components/ui/User.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import type { SelectOption } from "$lib/components/ui/selectField";

	interface Props {
		isPull?: boolean;
		state: "open" | "closed" | "merged";
		authorHandle?: string;
		authorDid: string;
		createdAt: string;
		targetBranch?: string;
		targetBranchHref?: ResolvedPathname;
		assignee?: Person;
		assigneeOptions?: Person[];
		canEditAssignee?: boolean;
		onAssigneeChange?: (did: string) => void;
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
		assigneeOptions = [],
		canEditAssignee = false,
		onAssigneeChange,
		openedBy = false,
		extraInfo
	}: Props = $props();

	const assignedToAuthor = $derived(assignee?.did !== undefined && assignee.did === authorDid);

	const assigneeChoices = $derived<SelectOption[]>(
		assigneeOptions
			.filter((person) => person.did !== undefined)
			.map((person) => ({
				value: person.did ?? "",
				label: person.handle ?? person.did ?? ""
			}))
	);
</script>

{#snippet person(who: Person)}
	{#if who.did}
		<ProfilePopover did={who.did}>
			<User handle={who.handle} did={who.did} link vouchBadge={who.did === authorDid} />
		</ProfilePopover>
	{:else}
		<User handle={who.handle} link />
	{/if}
{/snippet}

{#snippet assigneePencil()}
	<Combobox
		align="right"
		options={assigneeChoices}
		value={assignee?.did ?? ""}
		onSelect={(did) => onAssigneeChange?.(did)}
		label="Assignee"
		placeholder="Select an assignee"
		searchPlaceholder="Filter people…"
		emptyLabel="No people"
		class="w-auto"
	>
		{#snippet trigger({ props })}
			<div
				class="opacity-0 transition group-hover/assignee:opacity-100 focus-within:opacity-100"
			>
				<Button
					{...props}
					variant="ghost"
					size="mini"
					icon={Pencil}
					aria-label="Change assignee"
				/>
			</div>
		{/snippet}
	</Combobox>
{/snippet}

<div class="flex flex-wrap items-center gap-x-2 gap-y-1.5 text-foreground-muted">
	<TicketStatePill {isPull} {state} />

	<span class="group/assignee ml-1 flex items-center gap-1.5">
		{#if openedBy}
			{assignee && assignedToAuthor ? "opened by and assigned to" : "opened by"}
		{/if}
		{@render person({ did: authorDid, handle: authorHandle })}
		{#if assignee && assignedToAuthor && canEditAssignee}
			{@render assigneePencil()}
		{/if}
	</span>

	{#if assignee && !assignedToAuthor}
		<Separator variant="dot" />
		<span class="group/assignee flex items-center gap-1.5">
			assigned to
			{@render person(assignee)}
			{#if canEditAssignee}
				{@render assigneePencil()}
			{/if}
		</span>
	{/if}

	<Separator variant="dot" />
	<TimeAgo value={createdAt} />

	{#if targetBranch}
		<Separator variant="dot" />
		<span class="ml-1">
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
