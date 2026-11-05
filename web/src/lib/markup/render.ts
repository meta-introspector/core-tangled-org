import { isMarkdownFile } from "#lib/markup/format.ts";
import type { MarkupContext } from "#lib/markup/paths.ts";
import { SOURCE_LIMIT, renderMarkdown } from "#lib/markup/markdown.ts";

export const renderMarkup = async (contents: string, ctx: MarkupContext): Promise<string> =>
	`<div data-markup>${await renderMarkdown(contents, ctx)}</div>`;

// a document keeps its code blocks whole
export const renderDocument = async (
	filename: string,
	contents: string,
	ctx: MarkupContext
): Promise<string | null> =>
	isMarkdownFile(filename) && contents.length <= SOURCE_LIMIT
		? renderMarkup(contents, { ...ctx, collapseCode: false })
		: null;
