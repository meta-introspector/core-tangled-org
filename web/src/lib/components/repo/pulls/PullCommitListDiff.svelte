<script lang="ts">
	import type { CommitSummary } from "$lib/components/repo/types";

	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import RangeSelector, {
		type Range,
		type RowActions
	} from "$lib/components/ui/RangeSelector.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import PullCommitRow from "$lib/components/repo/pulls/PullCommitRow.svelte";

	interface Props {
		commits: CommitSummary[];
		pipelineStatuses?: Promise<CommitStatuses>;
		commitRange: Range;
		oncommitCommits: (range: Range) => void;
	}

	let { commits, pipelineStatuses, commitRange, oncommitCommits }: Props = $props();

	const items = $derived<(CommitSummary | "base")[]>([...commits, "base"]);
</script>

{#snippet row(i: number, item: CommitSummary | "base", actions: RowActions)}
	{#if item === "base"}
		<div
			role="none"
			onpointerenter={actions.onpointerenter}
			onpointerleave={actions.onpointerleave}
			class="flex h-10 flex-1 items-center px-3"
		>
			<Link onclick={actions.onclick}>Base</Link>
		</div>
	{:else}
		<PullCommitRow
			commit={item}
			{pipelineStatuses}
			highlight={commitRange.start == i}
			{...actions}
		/>
	{/if}
{/snippet}

<RangeSelector
	{items}
	{row}
	minLength={2}
	muteFullSelection
	mode="select-top"
	bind:range={() => commitRange, (next) => oncommitCommits(next)}
/>
