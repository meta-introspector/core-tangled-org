<script module lang="ts">
	import { type Range } from "$lib/components/ui/RangeSelector.svelte";

	export type PullCommitSelection =
		| {
				mode: "range";
				range: Range;
				whole: boolean;
				oncommit: (range: Range, whole: boolean) => void;
		  }
		| { mode: "change"; changeId: string; onselect: (changeId: string) => void };
</script>

<script lang="ts">
	import RangeSelector, { type RowActions } from "$lib/components/ui/RangeSelector.svelte";
	import GraphCell, { type Band } from "$lib/components/ui/GraphCell.svelte";
	import type { CommitStatuses } from "$lib/api/commitStatuses";
	import type { CommitSummary } from "$lib/components/repo/types";
	import PullCommitRow from "$lib/components/repo/pulls/PullCommitRow.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		commits: CommitSummary[];
		pipelineStatuses?: Promise<CommitStatuses>;
		selection: PullCommitSelection;
		showChangeIds?: boolean;
	}

	let { commits, pipelineStatuses, selection, showChangeIds = $bindable(true) }: Props = $props();

	const hasChangeIds = $derived(commits.some((commit) => commit.changeId !== undefined));
	const toggleIds = $derived(hasChangeIds ? () => (showChangeIds = !showChangeIds) : undefined);

	// where row `i` sits inside a range, so the row can style its own ends
	function band(i: number, { start, end }: Range): Band {
		if (i < start || i > end) return "none";
		if (start === end) return "only";
		if (i === start) return "first";
		if (i === end) return "last";
		return "middle";
	}

	const items = $derived<(CommitSummary | "base")[]>([...commits, "base"]);

	const resetRange = () => {
		if (selection.mode === "range")
			selection.oncommit({ start: 0, end: items.length - 1 }, true);
	};

	const listRange = $derived({ start: 0, end: commits.length - 1 });

	// a repo without jj change ids has no stable identity to narrow to, so those
	// rows stay inert -- the url slot only carries a change id
	const selected = $derived(
		selection.mode === "change" && selection.changeId
			? commits.findIndex((commit) => commit.changeId === selection.changeId)
			: -1
	);

	const allSelected = $derived(selected < 0);

	const authors = $derived(commits.map((commit) => commit.authorDid ?? commit.authorName));
	const showAvatars = $derived(authors.some((author) => author !== authors[0]));

	let palette = $derived(
		allSelected
			? "--range-accent: var(--color-foreground-placeholder); --range-fill: var(--color-background-inset); --range-mid: var(--color-background-muted); --range-line: light-dark(#e2e4e8, #515968)"
			: "--range-accent: var(--color-background-info-emphasis); --range-fill: var(--color-background-info-subtle); --range-mid: var(--color-background-info-subtle-hover); --range-line: light-dark(#dae3ff, #403ab3)"
	);
</script>

{#snippet rangeRow(_i: number, item: CommitSummary | "base", actions: RowActions)}
	{#if item === "base"}
		<div class="relative flex h-10 flex-1 items-center px-sm">
			<button
				type="button"
				class="absolute inset-0 cursor-pointer"
				aria-label="Show all changes"
				onclick={resetRange}
			></button>
			<span class="pointer-events-none relative text-foreground-muted">Base</span>
		</div>
	{:else}
		<PullCommitRow
			commit={item}
			{pipelineStatuses}
			showAvatar={showAvatars}
			showChangeId={showChangeIds}
			ontoggleIds={toggleIds}
			{...actions}
		/>
	{/if}
{/snippet}

{#if selection.mode === "range"}
	{@const commitRange = selection.range}
	{@const oncommit = selection.oncommit}
	<RangeSelector
		{items}
		row={rangeRow}
		minLength={2}
		muteFullSelection
		mode="select-top"
		whole={selection.whole}
		bind:range={() => commitRange, (next) => oncommit(next, false)}
	/>
{:else}
	{@const onselect = selection.onselect}
	<div style={palette}>
		<div
			class="relative flex min-h-10 rounded-sm outline-border-default {allSelected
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
					band={allSelected ? "only" : "none"}
					direction="horizontal"
					fill
					tail
					style="--graph-line: var(--range-accent)"
					class="absolute top-0 left-0 z-10"
				/>
			</button>
			<div class="flex h-10 flex-1 items-center px-sm">
				<button type="button" class="cursor-pointer" onclick={() => onselect("")}>
					All changes
				</button>
			</div>
		</div>
		<Separator class="my-2.5" />
		{#each commits as commit, i (i)}
			{@const isRowSelected = selected === i}
			{@const focusable = commit.changeId !== undefined}
			{@const focus = focusable ? () => onselect(commit.changeId ?? "") : undefined}
			<div
				class="relative flex min-h-10 rounded-sm outline-border-default {isRowSelected
					? 'bg-background-inset outline'
					: focusable
						? 'hover:bg-background-subtle'
						: ''}"
			>
				<div class="relative inset-y-0 w-10">
					<GraphCell band={band(i, listRange)} tail class="absolute inset-y-0" />
					<GraphCell
						band={isRowSelected || selected < 0 ? "only" : "none"}
						direction="horizontal"
						fill={isRowSelected}
						tail
						style="--graph-line: var(--range-accent)"
						class="absolute top-0 left-0 z-10 h-13"
					/>
				</div>
				<PullCommitRow
					{commit}
					{pipelineStatuses}
					showAvatar={showAvatars}
					showChangeId={showChangeIds}
					ontoggleIds={toggleIds}
					onclick={focus}
				/>
			</div>
		{/each}
	</div>
{/if}
