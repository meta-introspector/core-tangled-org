<script lang="ts">
	import Pencil from "$icon/pencil";
	import type { KnotOrigin } from "$lib/api/syntax";
	import Trash2 from "$icon/trash-2";
	import Globe from "$icon/globe";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import TicketBody from "$lib/components/repo/tickets/TicketBody.svelte";
	import TicketForm from "$lib/components/repo/tickets/TicketForm.svelte";
	import TicketInfoBar from "$lib/components/repo/tickets/TicketInfoBar.svelte";
	import { createAction } from "$lib/action.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createReporting } from "$lib/components/moderation/reporting.svelte";
	import type { MarkupContext } from "$lib/markup";
	import type { Snippet } from "svelte";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import type { ReactionGroup } from "$lib/components/reaction/reactions";
	import type { Person } from "$lib/components/repo/tickets/TicketInfoBar.svelte";
	import type { ResolvedPathname } from "$app/types";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "$lib/motion/spring";

	interface Props {
		// ticketView
		ticket: {
			uri: string;
			cid: string;
			rkey: string;
			title: string;
			body: string;
			bodyHtml: string | null;
			state: "open" | "closed" | "completed";
			author: {
				// profileViewBasic
				did: string;
				handle?: string;
			};
			createdAt: string;
			targetBranch?: string;
		};
		markup: MarkupContext;
		reactions?: ReactionGroup[];
		knot?: KnotOrigin;
		reactionsAlwaysShow?: boolean;
		targetBranchHref?: ResolvedPathname;
		branches?: string[];
		defaultBranch?: string;
		assignee?: Person;
		assigneeOptions?: Person[];
		canEditAssignee?: boolean;
		onAssigneeChange?: (assignee: Person) => void;
		onedit?: (input: { title: string; body: string; targetBranch?: string }) => Promise<void>;
		ondelete?: () => Promise<void>;
		extraActions?: Snippet;
		extraInfo?: Snippet;
		footer?: Snippet;
		collapsed?: boolean;
	}

	let {
		ticket,
		markup,
		reactions = [],
		knot,
		reactionsAlwaysShow = false,
		targetBranchHref,
		branches,
		defaultBranch,
		assignee,
		assigneeOptions,
		canEditAssignee = false,
		onAssigneeChange,
		onedit,
		ondelete,
		extraActions,
		extraInfo,
		footer,
		collapsed = false
	}: Props = $props();

	const auth = getAuth();
	const reporting = createReporting();
	const isAuthor = $derived(auth.currentDid === ticket.author.did);
	const isPull = $derived(ticket.targetBranch !== undefined);
	const showActionRow = $derived(
		reactions.length > 0 || (reactionsAlwaysShow && auth.currentUser !== null)
	);

	let editing = $state(false);
	let deleteConfirmOpen = $state(false);

	const remove = createAction(async () => {
		if (!ondelete) return;
		await ondelete();
	});

	const confirmRemove = async () => {
		await remove.run();
		if (!remove.error) deleteConfirmOpen = false;
	};
</script>

<div class="flex flex-col">
	<header class="flex flex-wrap items-center gap-xs">
		<h1 class="flex-1 typography-paragraph-large wrap-anywhere">
			<span data-testid="ticketTitle" class="font-medium"
				>{editing ? "Editing" : ticket.title}</span
			>
			<span class="typography-monospace-large text-foreground-muted">#{ticket.rkey}</span>
		</h1>
		<div class="ml-auto flex items-center gap-2xs self-start">
			{#if extraActions}
				<div class="flex items-center gap-2xs">
					{@render extraActions()}
				</div>
			{/if}
			<MoreMenu
				label={isPull
					? "More actions for this pull request"
					: "More actions for this issue"}
			>
				{#if isAuthor && onedit && !editing}
					<DropdownItem icon={Pencil} aria-label="Edit" onclick={() => (editing = true)}>
						Edit
					</DropdownItem>
				{/if}
				{#if isAuthor && ondelete}
					<DropdownItem
						icon={Trash2}
						danger={true}
						aria-label="Delete"
						disabled={remove.loading}
						onclick={() => (deleteConfirmOpen = true)}
					>
						Delete
					</DropdownItem>
				{/if}
				{#if isAuthor && (onedit || ondelete)}
					<Separator />
				{/if}
				<DropdownItem
					icon={Globe}
					onclick={() => navigator.clipboard.writeText(ticket.uri)}
				>
					Copy AT URI
				</DropdownItem>
				{#if reporting.canReport(ticket.author.did)}
					<Separator />
				{/if}
				<ReportItems
					subjectUri={ticket.uri}
					subjectCid={ticket.cid}
					subjectNoun={isPull ? "pull request" : "issue"}
					authorDid={ticket.author.did}
					authorHandle={ticket.author.handle ?? ticket.author.did}
				/>
			</MoreMenu>
		</div>
	</header>
	<div
		class="fold"
		data-collapsed={collapsed && !editing ? "" : undefined}
		inert={collapsed && !editing}
		style:--fold-duration="{CROSSFADE_DURATION}ms"
		style:--fold-easing={CROSSFADE_EASING}
	>
		<div class="min-h-0 overflow-hidden">
			<div class={["flex flex-col gap-xl", editing ? "pt-xl" : "pt-sm"]}>
				{#if !editing}
					<TicketInfoBar
						{isPull}
						state={ticket.state}
						authorHandle={ticket.author.handle}
						authorDid={ticket.author.did}
						createdAt={ticket.createdAt}
						targetBranch={ticket.targetBranch}
						{targetBranchHref}
						{assignee}
						openedBy
						stacked
						{extraInfo}
					/>
				{/if}
				{#if editing && onedit}
					<TicketForm
						{markup}
						mode="edit"
						title={ticket.title}
						body={ticket.body}
						targetBranch={ticket.targetBranch}
						{branches}
						{defaultBranch}
						{assignee}
						{assigneeOptions}
						{canEditAssignee}
						onsubmit={async ({ assignee: picked, ...input }) => {
							await onedit(input);
							if (picked?.did && picked.did !== assignee?.did)
								onAssigneeChange?.(picked);
							editing = false;
						}}
						oncancel={() => (editing = false)}
					/>
				{:else if ticket.body}
					<TicketBody body={ticket.body} bodyHtml={ticket.bodyHtml} />
				{/if}
				{@render footer?.()}
				{#if !editing && showActionRow}
					<Reactions
						{reactions}
						subjectUri={ticket.uri}
						subjectCid={ticket.cid}
						{knot}
						alwaysShow={reactionsAlwaysShow}
					/>
				{/if}
				<ErrorAlert label={remove.error} />
			</div>
		</div>
	</div>
</div>
<ConfirmModal
	bind:open={deleteConfirmOpen}
	title={isPull ? "Delete this pull request?" : "Delete this issue?"}
	description="This cannot be undone."
	confirmLabel={isPull ? "Delete pull request" : "Delete issue"}
	loading={remove.loading}
	onconfirm={confirmRemove}
/>

<style>
	.fold {
		display: grid;
		grid-template-rows: 1fr;
		transition: grid-template-rows var(--fold-duration) var(--fold-easing);
	}

	.fold[data-collapsed] {
		grid-template-rows: 0fr;
	}

	@media (prefers-reduced-motion: reduce) {
		.fold {
			transition: none;
		}
	}
</style>
