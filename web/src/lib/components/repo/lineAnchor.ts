import type { SelectedLineRange, SelectionSide } from "@pierre/diffs";

const LINE_ANCHOR_RE = /^#L(\d+)(?:-L?(\d+))?$/;

export const parseLineAnchor = (hash: string): SelectedLineRange | null => {
	const match = LINE_ANCHOR_RE.exec(hash);
	if (!match) return null;
	const first = Number(match[1]);
	const last = match[2] === undefined ? first : Number(match[2]);
	if (first < 1 || last < 1) return null;
	return { start: Math.min(first, last), end: Math.max(first, last) };
};

export const lineNumbers = ({ start, end }: { start: number; end: number }): string =>
	start === end ? `${start}` : `${start}-${end}`;

export const lineAnchor = (range: SelectedLineRange | null): string => {
	if (!range) return "";
	return `#L${lineNumbers({ start: Math.min(range.start, range.end), end: Math.max(range.start, range.end) })}`;
};

export interface DiffLineSpan {
	start: number;
	end: number;
	side: SelectionSide;
	endSide: SelectionSide;
}

export const diffLineSpan = (range: SelectedLineRange): DiffLineSpan => {
	const side = range.side ?? "additions";
	const endSide = range.endSide ?? side;
	if (endSide !== side) return { start: range.start, end: range.end, side, endSide };
	return {
		start: Math.min(range.start, range.end),
		end: Math.max(range.start, range.end),
		side,
		endSide
	};
};

type SideLetter = "L" | "R";

const DIFF_LINE_ANCHOR_RE = /^([LR])(\d+)(?:-([LR])?(\d+))?$/;

const sideOf = (letter: string): SelectionSide => (letter === "L" ? "deletions" : "additions");

const letterOf = (side: SelectionSide): SideLetter => (side === "deletions" ? "L" : "R");

export const parseDiffLineAnchor = (anchor: string): SelectedLineRange | null => {
	const match = DIFF_LINE_ANCHOR_RE.exec(anchor);
	if (!match) return null;
	const side = sideOf(match[1]);
	const endSide = match[3] === undefined ? side : sideOf(match[3]);
	const first = Number(match[2]);
	const last = match[4] === undefined ? first : Number(match[4]);
	if (first < 1 || last < 1) return null;
	if (endSide !== side) return { start: first, side, end: last, endSide };
	return { start: Math.min(first, last), end: Math.max(first, last), side };
};

export const diffLineAnchor = (range: SelectedLineRange): string => {
	const span = diffLineSpan(range);
	if (span.endSide !== span.side) {
		return `${letterOf(span.side)}${span.start}-${letterOf(span.endSide)}${span.end}`;
	}
	return `${letterOf(span.side)}${lineNumbers(span)}`;
};
