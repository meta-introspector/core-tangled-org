import type { MarkupContext } from "$lib/markup/paths";

export const previewMarkup = async (
	contents: string,
	{ repo, ref, dir, sourceLines }: MarkupContext
): Promise<string | null> => {
	const response = await fetch("/_internal/markup", {
		method: "POST",
		headers: { "content-type": "application/json" },
		body: JSON.stringify({ contents, repo, ref, dir, sourceLines })
	});
	if (!response.ok) throw new Error(`markup render failed: ${response.status}`);
	const { html } = (await response.json()) as { html: string | null };
	return html;
};
