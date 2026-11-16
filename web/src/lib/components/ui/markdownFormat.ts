export interface Selection {
	value: string;
	start: number;
	end: number;
}

export interface Edit {
	from: number;
	to: number;
	insert: string;
	selectionStart: number;
	selectionEnd: number;
}

export type ListKind = "bullet" | "ordered" | "task";

const URL_PATTERN = /^https?:\/\/\S+$/;

export const wrap = ({ value, start, end }: Selection, marker: string): Edit => {
	const selected = value.slice(start, end);
	const before = value.slice(start - marker.length, start);
	const after = value.slice(end, end + marker.length);
	if (before === marker && after === marker) {
		return {
			from: start - marker.length,
			to: end + marker.length,
			insert: selected,
			selectionStart: start - marker.length,
			selectionEnd: end - marker.length
		};
	}
	if (
		selected.length >= marker.length * 2 &&
		selected.startsWith(marker) &&
		selected.endsWith(marker)
	) {
		const inner = selected.slice(marker.length, -marker.length);
		return {
			from: start,
			to: end,
			insert: inner,
			selectionStart: start,
			selectionEnd: start + inner.length
		};
	}
	return {
		from: start,
		to: end,
		insert: `${marker}${selected}${marker}`,
		selectionStart: start + marker.length,
		selectionEnd: end + marker.length
	};
};

const blockPadding = (value: string, from: number, to: number) => {
	const before = value.slice(0, from);
	const after = value.slice(to);
	const leading =
		before === "" || before.endsWith("\n\n") ? "" : before.endsWith("\n") ? "\n" : "\n\n";
	const trailing =
		after === "" || after.startsWith("\n\n") ? "" : after.startsWith("\n") ? "\n" : "\n\n";
	return { leading, trailing };
};

const insertBlock = (
	{ value, start, end }: Selection,
	block: string,
	select: [number, number]
): Edit => {
	const { leading, trailing } = blockPadding(value, start, end);
	const offset = start + leading.length;
	return {
		from: start,
		to: end,
		insert: `${leading}${block}${trailing}`,
		selectionStart: offset + select[0],
		selectionEnd: offset + select[1]
	};
};

export const code = (selection: Selection): Edit =>
	selection.value.slice(selection.start, selection.end).includes("\n")
		? codeBlock(selection)
		: wrap(selection, "`");

export const codeBlock = (selection: Selection): Edit => {
	const selected = selection.value.slice(selection.start, selection.end);
	return insertBlock(selection, `\`\`\`\n${selected}\n\`\`\``, [4, 4 + selected.length]);
};

export const link = ({ value, start, end }: Selection): Edit => {
	const selected = value.slice(start, end);
	if (URL_PATTERN.test(selected)) {
		return {
			from: start,
			to: end,
			insert: `[](${selected})`,
			selectionStart: start + 1,
			selectionEnd: start + 1
		};
	}
	const urlStart = start + selected.length + 3;
	return {
		from: start,
		to: end,
		insert: `[${selected}](url)`,
		selectionStart: urlStart,
		selectionEnd: urlStart + 3
	};
};

export const pasteLink = ({ value, start, end }: Selection, pasted: string): Edit | null => {
	const selected = value.slice(start, end);
	const url = pasted.trim();
	if (selected.trim() === "" || selected.includes("\n")) return null;
	if (value.slice(start - 2, start) === "](" && value[end] === ")") return null;
	if (!URL_PATTERN.test(url) || URL_PATTERN.test(selected)) return null;
	const insert = `[${selected}](${url})`;
	return {
		from: start,
		to: end,
		insert,
		selectionStart: start + insert.length,
		selectionEnd: start + insert.length
	};
};

export const image = ({ value, start, end }: Selection): Edit => {
	const selected = value.slice(start, end);
	const urlStart = start + selected.length + 4;
	return {
		from: start,
		to: end,
		insert: `![${selected}](url)`,
		selectionStart: urlStart,
		selectionEnd: urlStart + 3
	};
};

export const separator = (selection: Selection): Edit =>
	insertBlock({ ...selection, start: selection.end }, "---", [3, 3]);

const escapeAttribute = (value: string) =>
	value.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");

export const uploadedImages = (
	selection: Selection,
	images: { url: string; width: number; height: number }[]
): Edit => {
	const selected = selection.value.slice(selection.start, selection.end).replace(/\s+/g, " ");
	const alt = escapeAttribute(selected.trim() || "Image");
	const prefix = '<img alt="';
	const tags = images.map(
		({ url, width, height }) =>
			`${prefix}${alt}" src="${escapeAttribute(url)}" width="${width}" height="${height}">`
	);
	const block = tags.join("\n\n");
	const last = block.length - (tags.at(-1) ?? "").length + prefix.length;
	return insertBlock(selection, block, [last, last + alt.length]);
};

export const table = (selection: Selection): Edit =>
	insertBlock(
		{ ...selection, start: selection.end },
		"| Column | Column |\n| ------ | ------ |\n| Cell   | Cell   |",
		[2, 8]
	);

const LIST_PREFIX: Record<ListKind, (index: number) => string> = {
	bullet: () => "- ",
	ordered: (index) => `${index + 1}. `,
	task: () => "- [ ] "
};

const LIST_MATCH: Record<ListKind, RegExp> = {
	bullet: /^- (?!\[[ xX]\] )/,
	ordered: /^\d+\. /,
	task: /^- \[[ xX]\] /
};

const prefixLines = (
	{ value, start, end }: Selection,
	match: RegExp,
	prefix: (index: number) => string,
	strip?: RegExp
): Edit => {
	const from = value.lastIndexOf("\n", start - 1) + 1;
	const lineEnd = value.indexOf("\n", end);
	const to = lineEnd === -1 ? value.length : lineEnd;
	const lines = value.slice(from, to).split("\n");
	const prefixed = lines.every((line) => match.test(line));
	const next = lines.map((line, index) =>
		prefixed
			? line.replace(match, "")
			: `${prefix(index)}${strip ? line.replace(strip, "") : line}`
	);
	const insert = next.join("\n");
	if (lines.length === 1) {
		const shift = insert.length - lines[0].length;
		return {
			from,
			to,
			insert,
			selectionStart: Math.max(from, start + shift),
			selectionEnd: Math.max(from, end + shift)
		};
	}
	return { from, to, insert, selectionStart: from, selectionEnd: from + insert.length };
};

export const list = (selection: Selection, kind: ListKind): Edit =>
	prefixLines(selection, LIST_MATCH[kind], LIST_PREFIX[kind]);

export const quote = (selection: Selection): Edit => prefixLines(selection, /^> /, () => "> ");

export type HeadingLevel = 1 | 2 | 3;

export const heading = (selection: Selection, level: HeadingLevel): Edit =>
	prefixLines(selection, new RegExp(`^#{${level}} `), () => `${"#".repeat(level)} `, /^#{1,6} /);

export const insertInline = ({ value, start, end }: Selection, text: string): Edit => {
	const before = value.slice(0, start);
	const after = value.slice(end);
	const lineBefore = before.slice(before.lastIndexOf("\n") + 1);
	const lineAfter = after.split("\n", 1)[0];
	const [leading, trailing] =
		start !== end || lineBefore === ""
			? ["", ""]
			: lineAfter.trim() === ""
				? ["\n", ""]
				: [/\s$/.test(before) ? "" : " ", /^\s/.test(after) ? "" : " "];
	const insert = `${leading}${text}${trailing}`;
	const caret = start + insert.length;
	return { from: start, to: end, insert, selectionStart: caret, selectionEnd: caret };
};

export const inlineCode = (text: string): string => {
	const longest = Math.max(0, ...Array.from(text.matchAll(/`+/g), ([run]) => run.length));
	const fence = "`".repeat(longest + 1);
	const pad = text.startsWith("`") || text.endsWith("`") ? " " : "";
	return `${fence}${pad}${text}${pad}${fence}`;
};

export const markdownLink = (label: string, url: string): string =>
	`[${label}](<${url.replace(/[<>\r\n]/g, encodeURIComponent)}>)`;

export interface Trigger {
	char: "@" | "#" | "/";
	query: string;
	repo?: string;
	from: number;
	to: number;
}

const TRIGGER_PATTERN = /(?:^|[\s(])((?:[\w.:-]+\/[\w.-]+)?)([@#/])([\w.-]*)$/;

export const findTrigger = (value: string, caret: number): Trigger | null => {
	const lineStart = value.lastIndexOf("\n", caret - 1) + 1;
	const match = TRIGGER_PATTERN.exec(value.slice(lineStart, caret));
	if (!match) return null;
	const [, repo, char, query] = match;
	if (repo && char !== "#") return null;
	return {
		char: char as Trigger["char"],
		query,
		...(repo ? { repo } : {}),
		from: caret - query.length - 1 - repo.length,
		to: caret
	};
};

export const applyEdit = (textarea: HTMLTextAreaElement, edit: Edit) => {
	textarea.focus();
	textarea.setSelectionRange(edit.from, edit.to);
	const applied =
		edit.insert === ""
			? document.execCommand("delete")
			: document.execCommand("insertText", false, edit.insert);
	if (!applied) {
		textarea.setRangeText(edit.insert, edit.from, edit.to, "end");
		textarea.dispatchEvent(new Event("input", { bubbles: true }));
	}
	textarea.setSelectionRange(edit.selectionStart, edit.selectionEnd);
};
