import type { FileDiffMetadata } from "@pierre/diffs";

export type DiffEntry = FileDiffMetadata | { note: string };

export const reservedRows = (
	file: { lines?: number; stat: { insertions: number; deletions: number } },
	split: boolean
): number =>
	split
		? (file.lines ?? file.stat.insertions + file.stat.deletions)
		: (file.lines ?? file.stat.insertions + file.stat.deletions) +
			Math.min(file.stat.insertions, file.stat.deletions);
