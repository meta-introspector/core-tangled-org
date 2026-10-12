import { error, json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import type { MarkupContext } from "$lib/markup/paths";
import { getPublicConfig } from "$lib/server/config";
import { SOURCE_LIMIT } from "$lib/server/markup/markdown";
import { renderMarkup } from "$lib/server/markup/render";

const text = (value: unknown, limit: number): value is string =>
	typeof value === "string" && value.length <= limit;

export const POST: RequestHandler = async ({ request, url, platform }) => {
	const body: unknown = await request.json().catch(() => null);
	if (typeof body !== "object" || body === null) error(400, "Invalid request");

	const { contents, repo, ref, dir, sourceLines } = body as Record<string, unknown>;
	if (!text(contents, SOURCE_LIMIT) || !text(repo, 512) || !text(ref, 512)) {
		error(400, "Invalid request");
	}
	if (dir !== undefined && !text(dir, 4096)) error(400, "Invalid request");

	const ctx: MarkupContext = {
		repo,
		ref,
		dir,
		host: url.host,
		camo: getPublicConfig(platform).camoEnabled,
		sourceLines: sourceLines === true
	};
	return json({ html: await renderMarkup(contents, ctx) });
};
