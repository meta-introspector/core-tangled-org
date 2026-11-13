<script lang="ts">
	import { type MarkupContext } from "#lib/markup/index.ts";
	import type { KnotOrigin } from "#lib/api/syntax.ts";
	import CommentCard from "#lib/components/comment/CommentCard.svelte";
	import type { CommentThread, ThreadInput } from "#lib/components/comment/comments.ts";
	import { revealComment } from "#lib/components/comment/reveal.ts";
	import TicketEvent from "#lib/components/repo/tickets/TicketEvent.svelte";
	import {
		timelineOf,
		type TicketEvent as TicketEventData
	} from "#lib/components/repo/tickets/ticketEvents.ts";

	interface Props {
		threads: CommentThread[];
		events?: TicketEventData[];
		subjectUri: string;
		subjectCid?: string;
		markup: MarkupContext;
		knot?: KnotOrigin;
		onsubmitted?: (submitted: ThreadInput) => void;
		onedited?: (edited: ThreadInput) => void;
		ondeleted?: (uri: string) => void;
	}

	let {
		threads,
		events,
		subjectUri,
		subjectCid,
		markup,
		knot,
		onsubmitted,
		onedited,
		ondeleted
	}: Props = $props();

	const timeline = $derived(events && timelineOf(threads, events));
</script>

{#snippet card(thread: CommentThread)}
	<div in:revealComment|global={thread.self}>
		<CommentCard
			{thread}
			{subjectUri}
			{subjectCid}
			{markup}
			{knot}
			{onsubmitted}
			{onedited}
			{ondeleted}
		/>
	</div>
{/snippet}

{#if timeline}
	{#if timeline.length}
		<div class="flex flex-col">
			{#each timeline as item, index (item.id)}
				{#if item.kind === "event"}
					<TicketEvent event={item.event} last={index === timeline.length - 1} />
				{:else}
					{#if timeline[index - 1]?.kind !== "event"}
						<div aria-hidden="true" class="relative h-md">
							<div class="absolute inset-y-0 left-6 w-px bg-border-default"></div>
						</div>
					{/if}
					{@render card(item.thread)}
				{/if}
			{/each}
		</div>
	{/if}
{:else if threads.length}
	<div class="flex flex-col gap-md">
		{#each threads as thread (thread.self.uri)}
			{@render card(thread)}
		{/each}
	</div>
{/if}
