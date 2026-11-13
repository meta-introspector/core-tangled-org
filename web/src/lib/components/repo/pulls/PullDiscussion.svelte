<script lang="ts">
	import { onMount } from "svelte";
	import {
		filterCommentsByCommit,
		groupByVersion,
		type CommentView
	} from "#lib/components/comment/comments.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import type { KnotOrigin } from "#lib/api/syntax.ts";
	import type { Blob } from "@atcute/lexicons/interfaces";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { MarkupContext } from "#lib/markup/index.ts";
	import PullReviewComment from "#lib/components/repo/pulls/PullReviewComment.svelte";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import { revealHeight } from "#lib/motion/reveal.ts";
	import { revealComment } from "#lib/components/comment/reveal.ts";
	import { RAIL_DURATION, railEasing } from "#lib/motion/spring.ts";
	import TicketEvent from "#lib/components/repo/tickets/TicketEvent.svelte";
	import type { TicketEvent as TicketEventData } from "#lib/components/repo/tickets/ticketEvents.ts";

	interface PullVersion {
		base: string;
		head: string;
		createdAt: string;
	}

	interface Props {
		ownerHandle: string;
		repoName: string;
		markup: MarkupContext;
		knot?: KnotOrigin;
		currentVersion: number;
		versions: PullVersion[];
		comments: CommentView[];
		events?: TicketEventData[];
		// the commits a comment's pin can name, so a filter sees the commit and not the oid
		commits: CommitSummary[];
		pipelineStatuses?: Promise<CommitStatuses>;
		filter?: (commit: CommitSummary) => boolean;
		onUpdateComment: (edited: CommentView, blobs: Blob[]) => Promise<void>;
		onDeleteComment: (comment: CommentView) => Promise<void>;
	}

	let {
		ownerHandle,
		repoName,
		markup,
		knot,
		currentVersion,
		versions,
		comments,
		events = [],
		commits,
		pipelineStatuses,
		filter,
		onUpdateComment,
		onDeleteComment
	}: Props = $props();

	const visible = $derived(filterCommentsByCommit(comments, commits, filter));
	const groups = $derived(
		groupByVersion(
			[
				...visible.map((comment) => ({
					kind: "comment" as const,
					id: comment.uri,
					createdAt: comment.createdAt,
					comment
				})),
				...(filter
					? []
					: events.map((event) => ({
							kind: "event" as const,
							id: event.id,
							createdAt: event.createdAt,
							event
						})))
			],
			versions
		)
	);

	// versions on screen at mount stay put, one that arrives later slides in
	let mounted = $state(false);
	onMount(() => {
		mounted = true;
	});
</script>

<div class="space-y-md px-xs pt-xs pb-48 max-sm:pb-xs">
	{#each groups as group (group.version ?? "pre")}
		<div
			in:revealHeight={{
				duration: mounted && !prefersReducedMotion.current ? RAIL_DURATION : 0,
				easing: railEasing
			}}
			class="space-y-md"
		>
			{#if group.version && group.version > 0}
				<Separator variant="line" />
			{/if}
			<div data-testid="roundGroup" data-version={group.version} class="space-y-xs">
				{#if group.version !== undefined}
					{@const isActive = group.version === currentVersion}
					{@const version = versions[group.version]}
					<div class="flex h-6 items-center justify-between px-xs">
						<div class="flex items-center gap-xs">
							<span
								data-testid="roundLabel"
								data-version={group.version}
								class:text-foreground-muted={!isActive}>v{group.version}</span
							>
							<TimeAgo class="text-foreground-subtle" value={version.createdAt} />
						</div>
						{#if pipelineStatuses}
							{#await pipelineStatuses then statuses}
								{#if statuses[version.head]}
									<PipelineWorkflows
										{ownerHandle}
										{repoName}
										size="mini"
										variant="symbol"
										pipeline={statuses[version.head]}
									/>
								{/if}
							{/await}
						{/if}
					</div>
				{/if}
				{#each group.items as item (item.id)}
					{#if item.kind === "event"}
						<TicketEvent
							event={item.event}
							subject="pull"
							variant="discussion"
							active={group.version === currentVersion}
						/>
					{:else}
						<div in:revealComment={item.comment}>
							<PullReviewComment
								comment={item.comment}
								{markup}
								{knot}
								onedit={onUpdateComment}
								ondelete={onDeleteComment}
								active={group.version === currentVersion}
							/>
						</div>
					{/if}
				{/each}
			</div>
		</div>
	{/each}
	{#if !visible.length}
		<EmptyState
			size="inline"
			message={filter ? "No comments on these commits." : "No comments yet."}
			class="p-xs"
		/>
	{/if}
</div>
