import { error } from "@sveltejs/kit";
import { toHttpError } from "#lib/api/load.ts";
import { formatPatch } from "#lib/api/knotmirror.ts";
import { parseRawCommit } from "#lib/api/repo.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

const diffBody = (patch: string): string => {
	const start = patch.search(/^diff --git /m);
	if (start === -1) return "";
	const end = patch.lastIndexOf("\n-- \n");
	return patch.slice(start, end > start ? end + 1 : undefined);
};

export const GET: RequestHandler = async (event) => {
	const spec = parseRawCommit(event.params.spec);
	if (!spec) error(404, "Not found");
	const ref = spec.ref.toLowerCase();

	const { git } = await resolveRepoFromParams(event);

	// TODO: root commits have no `${ref}^`, so they 404 here
	const patch = await formatPatch(
		git.ctx,
		{ repo: git.repo, from: `${ref}^`, to: ref },
		{ signal: event.request.signal }
	)
		.then((response) => response.text())
		.catch((cause) => toHttpError(cause, "Could not load commit"));

	const body = spec.format === "patch" ? patch : diffBody(patch);

	return new Response(body, {
		headers: {
			"content-type": "text/plain; charset=utf-8",
			"content-disposition": `inline; filename="${ref.slice(0, 7)}.${spec.format}"`
		}
	});
};
