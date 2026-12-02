<script lang="ts">
	import InlineMarkdown from "#lib/components/ui/InlineMarkdown.svelte";
	import type { Home } from "#lib/api/cob.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import type { MarkdownMention } from "#lib/api/markupMentions.ts";
	import type { Blob } from "@atcute/lexicons/interfaces";
	import { uploadPending } from "#lib/api/markupBlobs.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { didFromUri } from "#lib/api/uri.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import TicketMoreMenu from "#lib/components/repo/tickets/TicketMoreMenu.svelte";
	import TicketBody from "#lib/components/repo/tickets/TicketBody.svelte";
	import TicketForm from "#lib/components/repo/tickets/TicketForm.svelte";
	import TicketInfoBar from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import { createAction } from "#lib/action.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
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
			mentions?: MarkdownMention[];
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
		target: Home;
		privateRepo: boolean;
		reactionsAlwaysShow?: boolean;
		reactionsSummary?: "phone" | "always";
		reactionsClass?: string;
		targetBranchHref?: ResolvedPathname;
		source?: PullSource;
		branches?: string[];
		defaultBranch?: string;
		assignees?: Person[];
		assigneeOptions?: Person[];
		canEditAssignee?: boolean;
		onAssigneesChange?: (assignees: Person[]) => unknown;
		onedit?: (input: {
			title: string;
			body: string;
			targetBranch?: string;
			blobs: Blob[];
			mentions: MarkdownMention[];
		}) => Promise<void>;
		ondelete?: () => Promise<void>;
		canDelete?: boolean;
		extraActions?: Snippet;
		extraInfo?: Snippet;
		actionTrail?: Snippet;
		menuItems?: Snippet;
		editing?: boolean;
		deleteConfirmOpen?: boolean;
	}

	let {
		ticket,
		markup,
		reactions = [],
		target,
		privateRepo,
		reactionsAlwaysShow = false,
		reactionsSummary = "phone",
		reactionsClass,
		targetBranchHref,
		source,
		branches,
		defaultBranch,
		assignees = [],
		assigneeOptions,
		canEditAssignee = false,
		onAssigneesChange,
		onedit,
		ondelete,
		canDelete = false,
		extraActions,
		extraInfo,
		actionTrail,
		menuItems,
		editing = $bindable(false),
		deleteConfirmOpen = $bindable(false)
	}: Props = $props();

	const auth = getAuth();
	// the ticket lives in the repo's account, so its images do too
	const owner = $derived(didOf(didFromUri(ticket.uri)));
	const isAuthor = $derived(auth.currentDid === ticket.author.did);
	const isPull = $derived(ticket.targetBranch !== undefined);
	const showActionRow = $derived(
		reactions.length > 0 || (reactionsAlwaysShow && auth.currentUser !== null)
	);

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
				<span data-testid="ticketTitle"
					><InlineMarkdown text={ticket.title} links={false} medium /></span
				>
			{:else if !editing}
				<span data-testid="ticketTitle" class="text-foreground-subtle italic"
					>No title supplied</span
				>
			{/if}
			<span class="typography-monospace-large text-foreground-muted">#{ticket.rkey}</span>
		</h1>
		<div class="ml-auto flex items-center gap-2xs self-start">
			<TicketMoreMenu
				subject={ticket}
				{privateRepo}
				{isPull}
				canEdit={isAuthor && !!onedit}
				{editing}
				onedit={() => (editing = true)}
				canDelete={canDelete && !!ondelete}
				deleting={remove.loading}
				ondelete={() => (deleteConfirmOpen = true)}
				{menuItems}
			/>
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
				{assignees}
				openedBy
				stacked
				{extraInfo}
			/>
		{/if}
		{#if editing && onedit}
			<TicketForm
				mentions={ticket.mentions}
				{markup}
				{owner}
				mode="edit"
				title={ticket.title}
				body={ticket.body}
				targetBranch={ticket.targetBranch}
				{branches}
				{defaultBranch}
				{assignees}
				{assigneeOptions}
				{canEditAssignee}
				onsubmit={async ({ edit, assignees: picked }) => {
					if (edit) {
						const { pending, ...input } = edit;
						const blobs =
							pending.length && auth.agent
								? await uploadPending(
										auth.agent,
										createBobbinClient({ serviceUrl: auth.bobbinUrl }),
										owner,
										pending,
										input.body,
										target
									)
								: [];
						await onedit({ ...input, blobs });
					}
					if (picked) await onAssigneesChange?.(picked);
					editing = false;
				}}
				oncancel={() => (editing = false)}
			/>
		{:else if ticket.body}
			<TicketBody body={ticket.body} mentions={ticket.mentions} {markup} />
		{/if}
		{#if !editing && (showActionRow || actionTrail)}
			<div class="flex flex-wrap items-center gap-xs">
				{#if showActionRow}
					<Reactions
						{reactions}
						subjectUri={ticket.uri}
						subjectCid={ticket.cid}
						{target}
						alwaysShow={reactionsAlwaysShow}
						summarize={reactionsSummary}
						class={reactionsClass ? `shrink-0 ${reactionsClass}` : "shrink-0"}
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
