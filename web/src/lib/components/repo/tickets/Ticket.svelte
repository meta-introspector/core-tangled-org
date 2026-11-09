<script lang="ts">
	import Pencil from "$icon/pencil";
	import { didOf, type KnotOrigin } from "#lib/api/syntax.ts";
	import type { Blob } from "@atcute/lexicons/interfaces";
	import { uploadPending } from "#lib/api/markupBlobs.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { didFromUri } from "#lib/api/uri.ts";
	import Trash2 from "$icon/trash-2";
	import CopyMenuItem from "#lib/components/ui/CopyMenuItem.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ReportItems from "#lib/components/moderation/ReportItems.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import TicketBody from "#lib/components/repo/tickets/TicketBody.svelte";
	import TicketForm from "#lib/components/repo/tickets/TicketForm.svelte";
	import TicketInfoBar from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import { createAction } from "#lib/action.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createReporting } from "#lib/components/moderation/reporting.svelte.ts";
	import type { MarkupContext } from "#lib/markup/index.ts";
	import type { Snippet } from "svelte";
	import Reactions from "#lib/components/reaction/Reactions.svelte";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";
	import type { Person, PullSource } from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import type { ResolvedPathname } from "$app/types";

	interface Props {
		// ticketView
		ticket: {
			uri: string;
			cid: string;
			rkey: string;
			title: string;
			body: string;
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
		reactionsSummary?: "phone" | "always";
		targetBranchHref?: ResolvedPathname;
		source?: PullSource;
		branches?: string[];
		defaultBranch?: string;
		assignee?: Person;
		assigneeOptions?: Person[];
		canEditAssignee?: boolean;
		onAssigneeChange?: (assignee: Person) => unknown;
		onedit?: (input: {
			title: string;
			body: string;
			targetBranch?: string;
			blobs: Blob[];
		}) => Promise<void>;
		ondelete?: () => Promise<void>;
		canDelete?: boolean;
		extraActions?: Snippet;
		extraInfo?: Snippet;
		actionTrail?: Snippet;
		menuItems?: Snippet;
	}

	let {
		ticket,
		markup,
		reactions = [],
		knot,
		reactionsAlwaysShow = false,
		reactionsSummary = "phone",
		targetBranchHref,
		source,
		branches,
		defaultBranch,
		assignee,
		assigneeOptions,
		canEditAssignee = false,
		onAssigneeChange,
		onedit,
		ondelete,
		canDelete = false,
		extraActions,
		extraInfo,
		actionTrail,
		menuItems
	}: Props = $props();

	const auth = getAuth();
	// the ticket lives in the repo's account, so its images do too
	const owner = $derived(didOf(didFromUri(ticket.uri)));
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
			{#if editing}
				<span class="text-foreground-muted">Editing</span>
			{/if}
			{#if ticket.title.trim()}
				<span data-testid="ticketTitle" class="font-medium">{ticket.title}</span>
			{:else if !editing}
				<span data-testid="ticketTitle" class="text-foreground-subtle italic"
					>No title supplied</span
				>
			{/if}
			<span class="typography-monospace-large text-foreground-muted">#{ticket.rkey}</span>
		</h1>
		<div class="ml-auto flex items-center gap-2xs self-start">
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
				{#if canDelete && ondelete}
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
				{#if (isAuthor && onedit) || (canDelete && ondelete)}
					<Separator />
				{/if}
				{#if menuItems}
					{@render menuItems()}
				{/if}
				<CopyMenuItem value={ticket.uri} label="Copy AT URI" />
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
			{#if extraActions}
				<div class="flex items-center gap-2xs">
					{@render extraActions()}
				</div>
			{/if}
		</div>
	</header>
	<div class={["flex flex-col gap-xl", editing ? "pt-md" : "pt-sm"]}>
		{#if !editing}
			<TicketInfoBar
				{isPull}
				state={ticket.state}
				authorHandle={ticket.author.handle}
				authorDid={ticket.author.did}
				createdAt={ticket.createdAt}
				targetBranch={ticket.targetBranch}
				{targetBranchHref}
				{source}
				{assignee}
				openedBy
				stacked
				{extraInfo}
			/>
		{/if}
		{#if editing && onedit}
			<TicketForm
				{markup}
				{owner}
				mode="edit"
				title={ticket.title}
				body={ticket.body}
				targetBranch={ticket.targetBranch}
				{branches}
				{defaultBranch}
				{assignee}
				{assigneeOptions}
				{canEditAssignee}
				onsubmit={async ({ assignee: picked, pending, ...input }) => {
					const blobs =
						pending.length && auth.agent
							? await uploadPending(
									auth.agent,
									createBobbinClient({ serviceUrl: auth.bobbinUrl }),
									owner,
									pending,
									input.body
								)
							: [];
					await onedit({ ...input, blobs });
					if (picked?.did && picked.did !== assignee?.did)
						await onAssigneeChange?.(picked);
					editing = false;
				}}
				oncancel={() => (editing = false)}
			/>
		{:else if ticket.body}
			<TicketBody body={ticket.body} {markup} />
		{/if}
		{#if !editing && (showActionRow || actionTrail)}
			<!-- a trail can render nothing, like labels a visitor can't add, and an empty row
			     would still take a gap below the body -->
			<div class="flex flex-wrap items-center gap-xs not-has-[*]:hidden">
				{#if showActionRow}
					<Reactions
						{reactions}
						subjectUri={ticket.uri}
						subjectCid={ticket.cid}
						{knot}
						alwaysShow={reactionsAlwaysShow}
						summarize={reactionsSummary}
						class="shrink-0"
					/>
				{/if}
				{#if actionTrail}
					{@render actionTrail()}
				{/if}
			</div>
		{/if}
		<ErrorAlert label={remove.error} />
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
