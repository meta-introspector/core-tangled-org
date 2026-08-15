<script lang="ts">
	import { routePath } from "$lib/routes";
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import { createAction } from "$lib/action.svelte";
	import { deleteComment } from "$lib/api/comment";
	import { getAuth } from "$lib/auth.svelte";
	import CommentEditor from "$lib/components/comment/CommentEditor.svelte";
	import ReactionPicker from "$lib/components/reaction/ReactionPicker.svelte";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import {
		upsertViewerReaction,
		withoutViewerReaction,
		type ReactionKind
	} from "$lib/components/reaction/reactions";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import type { CommentView, ThreadInput } from "$lib/components/comment/comments";
	import type { MarkupContext } from "$lib/markup";

	// this component is the same as the appview's `fragments/comment/pullComment`: flat, with
	// no card and no replies. pull comments never thread, because `submissionComments` gives
	// only a flat list of the round's comments. because of this, it is not `CommentCard`, the
	// component for the issue UI.
	interface Props {
		comment: CommentView;
		// the pull this comment attaches to. an edited record points at the same pull.
		subjectUri: string;
		subjectCid?: string;
		markup: MarkupContext;
		onedited?: (edited: ThreadInput) => void;
		ondeleted?: (uri: string) => void;
	}

	let { comment, subjectUri, subjectCid, markup, onedited, ondeleted }: Props = $props();

	const auth = getAuth();
	const currentUser = $derived(auth?.currentUser ?? null);
	const isAuthor = $derived(currentUser?.did === comment.authorDid);

	let editing = $state(false);
	let reactions = $derived(comment.reactions ?? []);

	// the kinds the viewer reacted with, each one connected to its record's rkey. the
	// header picker needs this connection to remove a reaction the viewer added before.
	// SAFETY: the filter below keeps only groups that carry a viewerRkey.
	const reacted = $derived(
		new Map(
			reactions
				.filter((g) => g.isReacted && g.viewerRkey)
				.map((g) => [g.kind, g.viewerRkey!] as [ReactionKind, string])
		)
	);

	const onreacted = (kind: ReactionKind, rkey: string) => {
		if (!currentUser) return;
		reactions = upsertViewerReaction(reactions, kind, currentUser.handle, rkey);
	};

	const onunreacted = (kind: ReactionKind) => {
		if (!currentUser) return;
		reactions = reactions
			.map((g) => (g.kind === kind ? withoutViewerReaction(g, currentUser.handle) : g))
			.filter((g) => g.count > 0);
	};

	const remove = createAction(async () => {
		const agent = auth?.agent;
		if (!agent) return;
		await deleteComment(agent, comment.rkey);
		ondeleted?.(comment.uri);
	});

	const handleDelete = () => {
		if (!auth?.agent || remove.loading) return;
		if (!confirm("Are you sure you want to delete your comment?")) return;
		void remove.run();
	};

	const profileHref = (handle: string) => routePath(`/${handle}`);
</script>

<div class="group/comment mx-auto -ml-4 flex w-full gap-2 py-4">
	<div class="relative h-fit shrink-0">
		<a href={profileHref(comment.authorHandle)} class="no-underline">
			<Avatar
				handle={comment.authorHandle}
				did={comment.authorDid}
				size="full"
				class="size-8"
			/>
		</a>
	</div>
	<div class="min-w-0 flex-1">
		<div
			class="flex flex-wrap items-center gap-2 typography-paragraph-small text-foreground-subtle"
		>
			<a href={profileHref(comment.authorHandle)} class="no-underline hover:underline">
				{comment.authorHandle}
			</a>
			<span class="select-none before:content-['·']"></span>
			<!-- the timestamp is a permalink target. PullDiscussion's rail looks for this
			     hash to reveal the comment -->
			<a
				id="comment-{comment.rkey}"
				href="#comment-{comment.rkey}"
				class="no-underline hover:underline"
			>
				{#if comment.editedAt && !comment.deleted}
					Edited <TimeAgo value={comment.editedAt} />
				{:else}
					<TimeAgo value={comment.createdAt} />
				{/if}
			</a>
			{#if !comment.deleted}
				<div
					class="ml-auto flex items-center gap-4 opacity-0 group-hover/comment:opacity-100"
				>
					{#if currentUser}
						<ReactionPicker
							subjectUri={comment.uri}
							{reacted}
							{onreacted}
							{onunreacted}
						/>
					{/if}
					{#if isAuthor}
						<button
							type="button"
							aria-label="Edit comment"
							class="cursor-pointer text-foreground-subtle hover:text-foreground-default"
							onclick={() => (editing = true)}
						>
							<Pencil class="size-4" aria-hidden="true" />
						</button>
						<button
							type="button"
							aria-label="Delete comment"
							disabled={remove.loading}
							class="cursor-pointer text-foreground-danger hover:text-foreground-danger-strong disabled:opacity-50"
							onclick={handleDelete}
						>
							<Trash2 class="size-4" aria-hidden="true" />
						</button>
					{/if}
				</div>
			{/if}
		</div>

		<div class="comment-body">
			{#if comment.deleted}
				<div class="typography-paragraph-small text-foreground-subtle italic">
					[deleted by author]
				</div>
			{:else if editing}
				<CommentEditor
					{subjectUri}
					{subjectCid}
					authorDid={comment.authorDid}
					authorHandle={comment.authorHandle}
					rkey={comment.rkey}
					createdAt={comment.createdAt}
					body={comment.body}
					{markup}
					rows={4}
					placeholder="Edit your comment. Markdown is supported."
					submitLabel="Save"
					submitIcon={Pencil}
					autofocus
					onsubmitted={(edited) => {
						editing = false;
						onedited?.(edited);
					}}
					oncancel={() => (editing = false)}
				/>
			{:else}
				{#if comment.bodyHtml}
					<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitized in $lib/markup -->
					<article class="markup mb-1">{@html comment.bodyHtml}</article>
				{:else}
					<article class="mb-1 whitespace-pre-wrap text-foreground-default">
						{comment.body}
					</article>
				{/if}
				<Reactions
					{reactions}
					subjectUri={comment.uri}
					onchange={(next) => (reactions = next)}
				/>
			{/if}
			{#if remove.error}
				<ErrorAlert label={remove.error} />
			{/if}
		</div>
	</div>
</div>
