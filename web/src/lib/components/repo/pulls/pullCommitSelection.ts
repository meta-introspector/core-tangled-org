import type { Range } from "#lib/components/ui/RangeSelector.svelte";
import type { CommitSummary } from "#lib/components/repo/types.ts";

export type PullCommitSelection =
	| {
			mode: "range";
			range: Range;
			oncommit: (range: Range) => void;
	  }
	| { mode: "change"; changeId: string; onselect: (changeId: string) => void };

export const selectsAll = (selection: PullCommitSelection, commits: CommitSummary[]) =>
	selection.mode === "range"
		? selection.range.start === 0 && selection.range.end === commits.length - 1
		: !selection.changeId || !commits.some((commit) => commit.changeId === selection.changeId);

export const selectAll = (selection: PullCommitSelection, commits: CommitSummary[]) => {
	if (selection.mode === "range") selection.oncommit({ start: 0, end: commits.length - 1 });
	else selection.onselect("");
};
