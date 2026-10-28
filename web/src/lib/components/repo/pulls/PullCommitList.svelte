<script module lang="ts">
	import { type Range } from "#lib/components/ui/RangeSelector.svelte";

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
	import RangeSelector, { type RowActions } from "#lib/components/ui/RangeSelector.svelte";
	import GraphCell, { type Band } from "#lib/components/ui/GraphCell.svelte";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import PullCommitRow from "#lib/components/repo/pulls/PullCommitRow.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import DiffStatPill from "#lib/components/repo/DiffStatPill.svelte";
	import PipelineWorkflows from "#lib/components/repo/pipelines/PipelineWorkflows.svelte";
	import MessageSquare from "$icon/message-square";
	import type { LineStat } from "#lib/api/diff.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commits: CommitSummary[];
		pipelineStatuses?: Promise<CommitStatuses>;
		selection: PullCommitSelection;
		showChangeIds?: boolean;
		// the whole discussion, unpinned comments included, for the all changes row
		commentCount?: number;
	}

	let {
		ownerHandle,
		repoName,
		commits,
		pipelineStatuses,
		selection,
		showChangeIds = $bindable(true),
		commentCount
	}: Props = $props();

	// summed per commit, so a line a later commit rewrites counts twice
	const totalStat = $derived(
		commits.reduce<LineStat | undefined>(
			(sum, { stat }) =>
				stat
					? {
							insertions: (sum?.insertions ?? 0) + stat.insertions,
							deletions: (sum?.deletions ?? 0) + stat.deletions
						}
					: sum,
			undefined
		)
	);

	// the newest commit is the tip, so its pipeline covers every change
	const tip = $derived(commits[0]?.hash);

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

	const listRange = $derived({ start: 0, end: commits.length - 1 });

	// a repo without jj change ids has no stable identity to narrow to, so those
	// rows stay inert -- the url slot only carries a change id
	const selected = $derived(
		selection.mode === "change" && selection.changeId
			? commits.findIndex((commit) => commit.changeId === selection.changeId)
			: -1
	);

	const allSelected = $derived(selection.mode === "range" ? selection.whole : selected < 0);

	const selectAll = () => {
		if (selection.mode === "range") selection.oncommit(listRange, true);
		else selection.onselect("");
	};

	const authors = $derived(commits.map((commit) => commit.authorDid ?? commit.authorName));
	const showAvatars = $derived(authors.some((author) => author !== authors[0]));

	let palette = $derived(
		allSelected
			? "--range-accent: var(--color-foreground-placeholder); --range-fill: var(--color-background-inset); --range-mid: var(--color-background-muted); --range-line: light-dark(#e2e4e8, #515968)"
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
		showChangeId={showChangeIds}
		ontoggleIds={toggleIds}
		{...actions}
	/>
{/snippet}

<div style={palette}>
	<div
		class="relative flex min-h-10 rounded-md outline-border-default {allSelected
			? 'bg-background-inset outline'
			: 'hover:bg-background-subtle'}"
	>
		<button
			class="relative flex cursor-pointer hover:[--graph-dot:var(--range-accent)]"
			aria-label="Show all changes"
			onclick={selectAll}
		>
			{#if allSelected}
				<!-- the same ring RangeSelector puts around a lone selected row -->
				<div
					class="absolute top-2.5 left-2.5 size-5 rounded-full bg-(--range-fill) outline-1 outline-border-default"
				></div>
			{/if}
			<GraphCell band="only" />
			<GraphCell
				band={allSelected ? "only" : "none"}
				fill
				style="--graph-dot: var(--range-accent)"
				class="absolute inset-y-0 left-0"
			/>
		</button>
		<div class="relative flex h-10 flex-1 items-center gap-xs px-sm">
			<button
				type="button"
				class="absolute inset-0 cursor-pointer"
				aria-label="Show all changes"
				onclick={selectAll}
			></button>
			<span class="pointer-events-none relative">All changes</span>
			{#if pipelineStatuses && tip}
				{#await pipelineStatuses then statuses}
					{#if statuses[tip]}
						<div class="relative hidden shrink-0 sm:block">
							<PipelineWorkflows
								{ownerHandle}
								{repoName}
								size="mini"
								variant="symbol"
								pipeline={statuses[tip]}
							/>
						</div>
					{/if}
				{/await}
			{/if}
			<div class="pointer-events-none relative ml-auto hidden items-center gap-sm sm:flex">
				{#if commentCount}
					<div class="flex items-center gap-2xs text-foreground-muted">
						<span>{commentCount}</span>
						<MessageSquare class="size-3.5" />
					</div>
				{/if}
				{#if totalStat}
					<DiffStatPill stat={totalStat} size="small" />
				{/if}
			</div>
		</div>
	</div>
	<Separator class="my-2.5" />
	{#if selection.mode === "range"}
		{@const commitRange = selection.range}
		{@const oncommit = selection.oncommit}
		<RangeSelector
			items={commits}
			row={rangeRow}
			muteFullSelection
			mode="select-top"
			whole={selection.whole}
			bind:range={() => commitRange, (next) => oncommit(next, false)}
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
					showChangeId={showChangeIds}
					ontoggleIds={toggleIds}
					onclick={focus}
				/>
			</div>
		{/each}
	{/if}
</div>
