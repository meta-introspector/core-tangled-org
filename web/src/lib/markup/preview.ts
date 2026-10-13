import type { MarkupContext } from "$lib/markup/paths";

export const loadMarkup = () => import("$lib/markup/render");

export const renderPreview = async (
	contents: string,
	ctx: MarkupContext
): Promise<string | null> => {
	const { renderMarkup } = await loadMarkup();
	return renderMarkup(contents, ctx);
};
