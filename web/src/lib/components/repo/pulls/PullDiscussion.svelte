<script lang="ts">
	import { onMount } from "svelte";
	import {
		filterComments,
		groupByVersion,
		type CommentFilter,
		type CommentView
	} from "#lib/components/comment/comments.ts";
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
	import Button from "#lib/components/ui/Button.svelte";
	import type { ResolvedPathname } from "$app/types";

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
		versionHref: (version: number) => ResolvedPathname;
		comments: CommentView[];
		events?: TicketEventData[];
		pipelineStatuses?: CommitStatuses;
		filter: CommentFilter;
		preferChangeId?: boolean;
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
		versionHref,
		comments,
		events = [],
		pipelineStatuses,
		filter,
		preferChangeId,
		onUpdateComment,
		onDeleteComment
	}: Props = $props();

	const visible = $derived(filterComments(comments, filter));
	const groups = $derived(
		groupByVersion(
			[
				...visible.map((comment) => ({
					kind: "comment" as const,
					id: comment.uri,
					createdAt: comment.createdAt,
					comment
				})),
				...(filter.hideGeneral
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

<div class="space-y-md px-2xs pt-md pb-xs">
	{#each groups as group (group.version ?? "pre")}
		<div
			in:revealHeight={{
				duration: mounted && !prefersReducedMotion.current ? RAIL_DURATION : 0,
				easing: railEasing
			}}
			class="space-y-md"
		>
			{#if group.version && group.version > 0}
				<Separator />
			{/if}
			<div data-testid="roundGroup" data-version={group.version} class="group/version">
				{#if group.version !== undefined}
					{@const isActive = group.version === currentVersion}
					{@const version = versions[group.version]}
					<div
						class="flex h-6 items-center justify-between gap-xs px-xs typography-paragraph-small"
					>
						<div class="flex items-center gap-1.5">
							<span
								data-testid="roundLabel"
								data-version={group.version}
								class="flex w-6.5 shrink-0 justify-center"
								class:text-foreground-muted={!isActive}>v{group.version}</span
							>
							<TimeAgo class="text-foreground-subtle" value={version.createdAt} />
						</div>
						<div class="flex items-center gap-xs">
							{#if pipelineStatuses?.[version.head]}
								<PipelineWorkflows
									{ownerHandle}
									{repoName}
									size="mini"
									variant="symbol"
									pipeline={pipelineStatuses[version.head]}
								/>
							{/if}
							{#if !isActive}
								<Button
									variant="ghost"
									size="mini"
									href={versionHref(group.version)}
									data-sveltekit-noscroll
									data-sveltekit-reset="false"
									class="opacity-0 transition-[opacity,scale,background-color,color] group-focus-within/version:opacity-100 group-hover/version:opacity-100 max-sm:opacity-100 pointer-coarse:opacity-100"
									>View v{group.version}</Button
								>
							{/if}
						</div>
					</div>
				{/if}
				{#each group.items as item, index (item.id)}
					{#if item.kind === "event"}
						<TicketEvent
							event={item.event}
							subject="pull"
							variant="discussion"
							first={index === 0}
							last={index === group.items.length - 1}
							active={group.version === currentVersion}
						/>
					{:else}
						<div
							data-testid="discussionComment"
							class="my-xs"
							in:revealComment|global={item.comment}
						>
							<div class="min-h-0">
								<PullReviewComment
									comment={item.comment}
									{markup}
									{knot}
									onedit={onUpdateComment}
									ondelete={onDeleteComment}
									active={group.version === currentVersion}
									{preferChangeId}
								/>
							</div>
						</div>
					{/if}
				{/each}
			</div>
		</div>
	{/each}
	{#if !visible.length}
		<EmptyState
			size="inline"
			message={comments.length ? "No comments match the filters." : "No comments yet."}
			class="p-xs"
		/>
	{/if}
</div>
