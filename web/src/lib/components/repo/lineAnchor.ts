import type { SelectedLineRange } from "@pierre/diffs";

const LINE_ANCHOR_RE = /^#L(\d+)(?:-L?(\d+))?$/;

export const parseLineAnchor = (hash: string): SelectedLineRange | null => {
	const match = LINE_ANCHOR_RE.exec(hash);
	if (!match) return null;
	const first = Number(match[1]);
	const last = match[2] === undefined ? first : Number(match[2]);
	if (first < 1 || last < 1) return null;
	return { start: Math.min(first, last), end: Math.max(first, last) };
};

export const lineAnchor = (range: SelectedLineRange | null): string => {
	if (!range) return "";
	const start = Math.min(range.start, range.end);
	const end = Math.max(range.start, range.end);
	return start === end ? `#L${start}` : `#L${start}-${end}`;
};
