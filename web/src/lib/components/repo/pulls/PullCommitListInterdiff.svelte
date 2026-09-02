<script lang="ts">
	import { type Range } from "$lib/components/ui/RangeSelector.svelte";
	import GraphCell, { type Band } from "$lib/components/ui/GraphCell.svelte";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import type { CommitSummary } from "$lib/components/repo/types";
	import PullCommitRow from "$lib/components/repo/pulls/PullCommitRow.svelte";
	import Link from "$lib/components/ui/Link.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		commits: CommitSummary[];
		pipelineStatuses?: Promise<CommitStatuses>;
		// "" is the whole interdiff, otherwise the one change it is narrowed to
		changeId?: string;
		onselect: (changeId: string) => void;
	}

	let { commits, pipelineStatuses, changeId = "", onselect }: Props = $props();

	// where row `i` sits inside a range, so the row can style its own ends
	function band(i: number, { start, end }: Range): Band {
		if (i < start || i > end) return "none";
		if (start === end) return "only";
		if (i === start) return "first";
		if (i === end) return "last";
		return "middle";
	}

	const listRange = $derived({ start: 0, end: commits.length - 1 });

	// a repo without jj change ids has no stable identity to narrow to, so those
	// rows stay inert -- the url slot only carries a change id
	const selected = $derived(
		changeId ? commits.findIndex((commit) => commit.changeId === changeId) : -1
	);

	const muted = $derived(selected === -1);

	let palette = $derived(
		muted
			? "--range-accent: var(--color-foreground-placeholder); --range-fill: var(--color-background-subtle)"
			: "--range-accent: var(--color-background-info-emphasis); --range-fill: var(--color-background-info-subtle)"
	);
</script>

{#snippet selectAllRow()}
	{@const isSelected = selected < 0}
	<div
		class="relative flex min-h-10 rounded-sm outline-border-default {isSelected
			? 'bg-background-inset outline'
			: 'hover:bg-background-subtle'}"
	>
		<button
			class="relative size-10 cursor-pointer"
			aria-label="Show all changes"
			onclick={() => onselect("")}
		>
			<GraphCell class="h-13" band="only" direction="horizontal" fill tail />
			<GraphCell
				band={isSelected ? "only" : "none"}
				direction="horizontal"
				fill
				tail
				style="--graph-line: var(--range-accent)"
				class="absolute top-0 left-0 z-10"
			/>
		</button>
		<div class="flex h-10 flex-1 items-center px-3">
			<Link onclick={() => onselect("")}>All changes</Link>
		</div>
	</div>
{/snippet}

<div style={palette}>
	{@render selectAllRow()}
	<Separator class="my-2.5" />
	{#each commits as commit, i (i)}
		{@const isSelected = selected === i}
		{@const focusable = commit.changeId !== undefined}
		{@const focus = focusable ? () => onselect(commit.changeId ?? "") : undefined}
		<div
			class="relative flex min-h-10 rounded-sm outline-border-default {isSelected
				? 'bg-background-inset outline'
				: focusable
					? 'hover:bg-background-subtle'
					: ''}"
		>
			<button
				class="relative inset-y-0 w-10 {focusable ? 'cursor-pointer' : 'cursor-default'}"
				disabled={!focusable}
				aria-label="Show changes in {commit.shortHash}"
				onclick={focus}
			>
				<GraphCell band={band(i, listRange)} tail class="absolute inset-y-0" />
				<GraphCell
					band={isSelected || selected < 0 ? "only" : "none"}
					direction="horizontal"
					fill={isSelected}
					tail
					style="--graph-line: var(--range-accent)"
					class="absolute top-0 left-0 z-10 h-13"
				/>
			</button>
			<PullCommitRow
				{commit}
				{pipelineStatuses}
				highlight={isSelected || (i == 0 && selected < 0)}
				onclick={focus}
			/>
		</div>
	{/each}
</div>
