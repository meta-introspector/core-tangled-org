<script lang="ts">
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import Globe from "$icon/globe";
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import { deleteComment, eraseComment } from "$lib/api/comment";
	import { cobRefOf } from "$lib/api/cob";
	import { atUriOf, recordKeyOf, type KnotOrigin } from "$lib/api/syntax";
	import type { ViewerReaction } from "$lib/api/reaction";
	import { awaitDeletedRecord } from "$lib/api/awaitRecord";
	import { createBobbinClient } from "$lib/api/client";
	import { getAuth } from "$lib/auth.svelte";
	import { type MarkupContext } from "$lib/markup";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import { createReporting } from "$lib/components/moderation/reporting.svelte";
	import { createAuthorGate } from "$lib/components/moderation/gate.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import ReactionPicker from "$lib/components/reaction/ReactionPicker.svelte";
	import {
		upsertViewerReaction,
		viewerReactions,
		withoutViewerReaction,
		type ReactionGroup,
		type ReactionKind
	} from "$lib/components/reaction/reactions";
	import Comment from "$lib/components/comment/Comment.svelte";
	import CommentBox from "$lib/components/comment/CommentBox.svelte";
	import CommentEditor from "$lib/components/comment/CommentEditor.svelte";
	import type { CommentThread, CommentView, ThreadInput } from "$lib/components/comment/comments";
	import { createAction } from "$lib/action.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	interface Props {
		thread: CommentThread;
		subjectUri: string;
		subjectCid?: string;
		markup: MarkupContext;
		knot?: KnotOrigin;
		onsubmitted?: (submitted: ThreadInput) => void;
		onedited?: (edited: ThreadInput) => void;
		ondeleted?: (uri: string) => void;
	}

	let { thread, subjectUri, subjectCid, markup, knot, onsubmitted, onedited, ondeleted }: Props =
		$props();

	const auth = getAuth();
	const currentUser = $derived(auth?.currentUser ?? null);
	const reporting = createReporting();
	const selfGate = createAuthorGate(
		() => thread.self.moderation,
		() => thread.self.authorDid,
		() => thread.self.uri
	);

	let editingUri = $state<string | null>(null);

	let reactionsByUri = $derived.by(() => {
		const map: Record<string, ReactionGroup[]> = {};
		map[thread.self.uri] = thread.self.reactions ?? [];
		for (const reply of thread.replies) map[reply.uri] = reply.reactions ?? [];
		return map;
	});

	const setReactions = (uri: string, next: ReactionGroup[]) => {
		reactionsByUri = { ...reactionsByUri, [uri]: next };
	};

	const onReacted = (uri: string) => (kind: ReactionKind, mine: ViewerReaction) => {
		const viewer = currentUser;
		if (!viewer) return;
		setReactions(uri, upsertViewerReaction(reactionsByUri[uri] ?? [], kind, viewer, mine));
	};

	const onUnreacted = (uri: string) => (kind: ReactionKind) => {
		const viewer = currentUser;
		if (!viewer) return;
		setReactions(
			uri,
			(reactionsByUri[uri] ?? [])
				.map((g) => (g.kind === kind ? withoutViewerReaction(g, viewer.did) : g))
				.filter((g) => g.count > 0)
		);
	};

	const deleteSelected = createAction(async (comment: CommentView) => {
		if (!auth) return;
		// the knot checks permission itself, but a pds write has to come from the owner
		const agent = knot ? auth.agent : await auth.agentFor(comment.authorDid as Did);
		if (!agent) return;
		if (knot) await eraseComment(agent, knot, cobRefOf(comment));
		else await deleteComment(agent, recordKeyOf(comment.rkey));
		await awaitDeletedRecord(
			createBobbinClient({ serviceUrl: auth.bobbinUrl }),
			atUriOf(comment.uri)
		);
		ondeleted?.(comment.uri);
	});

	let deleteConfirmOpen = $state(false);
	let commentPendingDelete = $state<CommentView | null>(null);
	let commentPendingDeleteNoun = $state<"comment" | "reply">("comment");

	const handleDelete = (comment: CommentView, noun: "comment" | "reply") => {
		if (deleteSelected.loading) return;
		commentPendingDelete = comment;
		commentPendingDeleteNoun = noun;
		deleteConfirmOpen = true;
	};

	const deleteSelectedConfirmed = async () => {
		if (!commentPendingDelete) return;
		await deleteSelected.run(commentPendingDelete);
		if (!deleteSelected.error) deleteConfirmOpen = false;
	};
</script>

{#snippet commentActions(comment: CommentView, noun: "comment" | "reply")}
	<div
		class="flex items-center gap-3xs opacity-0 transition group-hover:opacity-100 focus-within:opacity-100"
	>
		{#if currentUser}
			<ReactionPicker
				subjectUri={comment.uri}
				subjectCid={comment.cid}
				{knot}
				reacted={viewerReactions(reactionsByUri[comment.uri] ?? [])}
				onreacted={onReacted(comment.uri)}
				onunreacted={onUnreacted(comment.uri)}
				dropdownOrigin="tr"
				dropdownAlign="right"
				triggerClass="hit-area-x-0.5 overflow-visible"
			/>
		{/if}
		<MoreMenu
			group="comment-actions"
			size="small"
			width="fit"
			triggerClass="hit-area-x-0.5 overflow-visible"
			label={`More actions for ${comment.authorHandle}'s ${noun}`}
		>
			{#if auth?.hasAccount(comment.authorDid)}
				<DropdownItem icon={Pencil} onclick={() => (editingUri = comment.uri)}>
					Edit {noun}
				</DropdownItem>
				<DropdownItem
					icon={Trash2}
					danger={true}
					disabled={deleteSelected.loading &&
						deleteSelected.args?.[0].uri === comment.uri}
					onclick={() => handleDelete(comment, noun)}
				>
					Delete {noun}
				</DropdownItem>
				<Separator />
			{/if}
			<DropdownItem icon={Globe} onclick={() => navigator.clipboard.writeText(comment.uri)}>
				Copy AT URI
			</DropdownItem>
			{#if reporting.canReport(comment.authorDid)}
				<Separator />
			{/if}
			<ReportItems
				subjectUri={comment.uri}
				subjectCid={comment.cid}
				subjectNoun={noun}
				authorDid={comment.authorDid}
				authorHandle={comment.authorHandle}
			/>
		</MoreMenu>
	</div>
{/snippet}

{#snippet commentEditor(
	comment: CommentView,
	replyUri: string | undefined,
	replyCid: string | undefined
)}
	<CommentEditor
		{subjectUri}
		{subjectCid}
		replyToUri={replyUri}
		replyToCid={replyCid}
		authorDid={comment.authorDid}
		authorHandle={comment.authorHandle}
		uri={comment.uri}
		createdAt={comment.createdAt}
		body={comment.body}
		{markup}
		{knot}
		rows={4}
		placeholder="Edit your comment. Markdown is supported."
		submitLabel="Save"
		submitIcon={Pencil}
		autofocus
		onsubmitted={(edited) => {
			editingUri = null;
			onedited?.(edited);
		}}
		oncancel={() => (editingUri = null)}
	/>
{/snippet}

{#snippet selfEditor()}
	{@render commentEditor(thread.self, undefined, undefined)}
{/snippet}

{#snippet selfActions()}
	{@render commentActions(thread.self, "comment")}
{/snippet}

<Card padding="none" class="overflow-visible bg-background-subtle dark:bg-background-default">
	<div
		data-testid="commentCard"
		data-uri={thread.self.uri}
		data-handle={thread.self.authorHandle}
		class="group overflow-clip rounded-t-md last:rounded-b-md last:*:border-b-0"
	>
		<Comment
			authorHandle={thread.self.authorHandle}
			authorDid={thread.self.authorDid}
			moderation={thread.self.moderation}
			gate={selfGate}
			createdAt={thread.self.createdAt}
			anchor={thread.self.rkey}
			body={thread.self.body}
			bodyHtml={thread.self.bodyHtml}
			variant="top"
			deleted={thread.self.deleted}
			reactions={reactionsByUri[thread.self.uri]}
			subjectUri={thread.self.uri}
			subjectCid={thread.self.cid}
			{knot}
			onreactionschange={(next) => setReactions(thread.self.uri, next)}
			editor={editingUri === thread.self.uri ? selfEditor : undefined}
			actions={thread.self.deleted ? undefined : selfActions}
		/>
	</div>

	{#if thread.replies.length}
		<div data-testid="replies" class="ml-2xl">
			{#each thread.replies as reply, i (reply.uri)}
				{#snippet replyEditor()}
					{@render commentEditor(reply, thread.self.uri, thread.self.cid)}
				{/snippet}
				{#snippet replyActions()}
					{@render commentActions(reply, "reply")}
				{/snippet}
				<div class="group relative isolate -ml-lg">
					<!-- thread connector; on the last reply it stops at the avatar's centre (h-8) -->
					<div
						class={`pointer-events-none absolute top-0 left-4 -z-10 w-px -translate-x-1 bg-border-default ${i === thread.replies.length - 1 ? "h-8" : "bottom-0"}`}
					></div>
					<Comment
						authorHandle={reply.authorHandle}
						authorDid={reply.authorDid}
						moderation={reply.moderation}
						createdAt={reply.createdAt}
						anchor={reply.rkey}
						body={reply.body}
						bodyHtml={reply.bodyHtml}
						variant="reply"
						reactions={reactionsByUri[reply.uri]}
						subjectUri={reply.uri}
						subjectCid={reply.cid}
						{knot}
						onreactionschange={(next) => setReactions(reply.uri, next)}
						editor={editingUri === reply.uri ? replyEditor : undefined}
						actions={replyActions}
					/>
				</div>
			{/each}
		</div>
	{/if}

	{#if deleteSelected.error}
		<div class="border-t border-border-default px-xl py-xs">
			<ErrorAlert label={deleteSelected.error} />
		</div>
	{/if}

	{#if (thread.self.deleted && !thread.self.cid) || selfGate.masked}
		<!-- deleted parent with no recoverable strongRef; nothing to reply against -->
	{:else if currentUser}
		<div class={thread.replies.length ? "border-t border-border-default" : ""}>
			<CommentBox
				variant="thread"
				{subjectUri}
				{subjectCid}
				replyToUri={thread.self.uri}
				replyToCid={thread.self.cid}
				authorDid={currentUser.did}
				authorHandle={currentUser.handle}
				{markup}
				{knot}
				{onsubmitted}
			/>
		</div>
	{:else}
		<div
			class={`flex items-center gap-xs rounded-b-md bg-background-default/50 px-xl py-xs ${thread.replies.length ? "border-t border-border-default" : ""}`}
		>
			<span class="text-foreground-muted">
				<a href={resolve("/login")} class="underline">Login</a> to leave a reply
			</span>
		</div>
	{/if}
</Card>

<ConfirmModal
	bind:open={deleteConfirmOpen}
	title="Delete {commentPendingDeleteNoun}?"
	description="This cannot be undone."
	confirmLabel="Delete"
	loading={deleteSelected.loading}
	onconfirm={deleteSelectedConfirmed}
/>
