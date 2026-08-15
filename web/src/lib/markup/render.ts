import { isMarkdownFile } from "./format";
import type { MarkupContext } from "./paths";

export const renderDocument = async (
	filename: string,
	contents: string,
	ctx: MarkupContext
): Promise<string | null> => {
	if (!isMarkdownFile(filename)) return null;
	const { SOURCE_LIMIT, renderMarkdown } = await import("./markdown");
	if (contents.length > SOURCE_LIMIT) return null;
	return renderMarkdown(contents, ctx);
};

// the same as renderDocument, but for content that is always markdown (an issue
// body or a comment body) and not a repo file with an extension to examine
export const renderMarkup = async (
	contents: string,
	ctx: MarkupContext
): Promise<string | null> => {
	const { SOURCE_LIMIT, renderMarkdown } = await import("./markdown");
	if (contents.length > SOURCE_LIMIT) return null;
	return renderMarkdown(contents, ctx);
};
