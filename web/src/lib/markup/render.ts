import type { MarkupContext } from "#lib/markup/paths.ts";
import type { MarkdownMention } from "#lib/markup/mentions.ts";
import { renderMarkdown } from "#lib/markup/markdown.ts";

export const renderMarkup = async (
	contents: string,
	mentions: MarkdownMention[] | undefined,
	ctx: MarkupContext
): Promise<string> => `<div data-markup>${await renderMarkdown(contents, mentions, ctx)}</div>`;
