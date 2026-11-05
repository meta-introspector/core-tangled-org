import type { MarkupContext } from "#lib/markup/paths.ts";
import { renderMarkdown } from "#lib/markup/markdown.ts";

export const renderMarkup = async (contents: string, ctx: MarkupContext): Promise<string> =>
	`<div data-markup>${await renderMarkdown(contents, ctx)}</div>`;
