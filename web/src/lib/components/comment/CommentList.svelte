<script lang="ts">
	import { type MarkupContext } from "#lib/markup/index.ts";
	import type { Home } from "#lib/api/cob.ts";
	import CommentCard from "#lib/components/comment/CommentCard.svelte";
	import type { CommentThread, ThreadInput } from "#lib/components/comment/comments.ts";
	import { revealComment } from "#lib/components/comment/reveal.ts";

	interface Props {
		threads: CommentThread[];
		subjectUri: string;
		subjectCid?: string;
		markup: MarkupContext;
		target: Home;
		privateRepo: boolean;
		onsubmitted?: (submitted: ThreadInput) => void;
		onedited?: (edited: ThreadInput) => void;
		ondeleted?: (uri: string) => void;
	}

	let {
		threads,
		subjectUri,
		subjectCid,
		markup,
		target,
		privateRepo,
		onsubmitted,
		onedited,
		ondeleted
	}: Props = $props();
</script>

{#if threads.length}
	<div class="flex flex-col gap-md">
		{#each threads as thread (thread.self.uri)}
			<div in:revealComment|global={thread.self}>
				<CommentCard
					{thread}
					{subjectUri}
					{subjectCid}
					{markup}
					{target}
					{privateRepo}
					{onsubmitted}
					{onedited}
					{ondeleted}
				/>
			</div>
		{/each}
	</div>
{/if}
