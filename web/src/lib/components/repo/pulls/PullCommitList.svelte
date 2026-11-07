<script module lang="ts">
	import { type Range } from "#lib/components/ui/RangeSelector.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	export type PullCommitSelection =
		| {
				mode: "range";
				range: Range;
				oncommit: (range: Range) => void;
		  }
		| { mode: "change"; changeId: string; onselect: (changeId: string) => void };

	// a range covering every commit, or no listed change picked, shows the whole diff
	export const selectsAll = (selection: PullCommitSelection, commits: CommitSummary[]) =>
		selection.mode === "range"
			? selection.range.start === 0 && selection.range.end === commits.length - 1
			: !selection.changeId ||
				!commits.some((commit) => commit.changeId === selection.changeId);

	export const selectAll = (selection: PullCommitSelection, commits: CommitSummary[]) => {
		if (selection.mode === "range") selection.oncommit({ start: 0, end: commits.length - 1 });
		else selection.onselect("");
	};
</script>

<script lang="ts">
	import RangeSelector, { type RowActions } from "#lib/components/ui/RangeSelector.svelte";
	import GraphCell, { type Band } from "#lib/components/ui/GraphCell.svelte";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import PullCommitRow from "#lib/components/repo/pulls/PullCommitRow.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commits: CommitSummary[];
		pipelineStatuses?: Promise<CommitStatuses>;
		selection: PullCommitSelection;
	}

	let { ownerHandle, repoName, commits, pipelineStatuses, selection }: Props = $props();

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
		selection.mode === "change" && selection.changeId
			? commits.findIndex((commit) => commit.changeId === selection.changeId)
			: -1
	);

	const allSelected = $derived(selectsAll(selection, commits));

	const changeIds = $derived(commits.flatMap(({ changeId }) => (changeId ? [changeId] : [])));
	const hasChangeIds = $derived(changeIds.length > 0);
	const hashes = $derived(commits.map(({ hash }) => hash));

	const authors = $derived(commits.map((commit) => commit.authorDid ?? commit.authorName));
	const showAvatars = $derived(authors.some((author) => author !== authors[0]));

	let palette = $derived(
		allSelected
			? "--range-accent: var(--color-foreground-placeholder); --range-fill: var(--color-background-inset); --range-mid: var(--color-background-strong); --range-line: var(--color-border-default)"
			: "--range-accent: var(--color-background-info-emphasis); --range-fill: var(--color-background-info-subtle); --range-mid: var(--color-background-info-subtle-hover); --range-line: light-dark(#dae3ff, #403ab3)"
	);
</script>

{#snippet rangeRow(_i: number, commit: CommitSummary, actions: RowActions)}
	<PullCommitRow
		{ownerHandle}
		{repoName}
		{commit}
		{pipelineStatuses}
		showAvatar={showAvatars}
		showChangeId={hasChangeIds}
		{changeIds}
		{hashes}
		{...actions}
	/>
{/snippet}

<div style={palette}>
	{#if selection.mode === "range"}
		{@const commitRange = selection.range}
		{@const oncommit = selection.oncommit}
		<RangeSelector
			items={commits}
			row={rangeRow}
			muteFullSelection
			mode="select-top"
			bind:range={() => commitRange, (next) => oncommit(next)}
		/>
	{:else}
		{@const onselect = selection.onselect}
		{#each commits as commit, i (i)}
			{@const isRowSelected = selected === i}
			{@const focusable = commit.changeId !== undefined}
			{@const focus = focusable ? () => onselect(commit.changeId ?? "") : undefined}
			<div
				class="relative flex min-h-10 rounded-md outline-border-default {isRowSelected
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
					{ownerHandle}
					{repoName}
					{commit}
					{pipelineStatuses}
					showAvatar={showAvatars}
					showChangeId={hasChangeIds}
					{changeIds}
					{hashes}
					onclick={focus}
				/>
			</div>
		{/each}
	{/if}
</div>
