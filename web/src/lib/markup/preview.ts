import type { MarkupContext } from "#lib/markup/paths.ts";
import type { MarkdownMention } from "#lib/markup/mentions.ts";

export const loadMarkup = () => import("#lib/markup/render.ts");

export const renderPreview = async (
	contents: string,
	mentions: MarkdownMention[] | undefined,
	ctx: MarkupContext
): Promise<string> => {
	const { renderMarkup } = await loadMarkup();
	return renderMarkup(contents, mentions, ctx);
};
