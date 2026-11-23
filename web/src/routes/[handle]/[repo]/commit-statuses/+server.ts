import { error, json } from "@sveltejs/kit";
import { createSpindleClient, queryPipelines } from "#lib/api/spindle.ts";
import { tryHostForKnot } from "#lib/api/_request.ts";
import { didOf } from "#lib/api/syntax.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import { statusesOf } from "#lib/api/commitStatuses.ts";
import type { RequestHandler } from "./$types";
import { didFromUri } from "#lib/api/index.ts";

export const GET: RequestHandler = async (event) => {
	const { view } = await resolveRepoFromParams(event);
	if (view.value.visibility === "private") error(404, "Not found");
	const repoDid = didFromUri(view.uri);
	const spindle = tryHostForKnot(view.value.spindle);

	const shas = [...new Set(event.url.searchParams.getAll("sha"))].slice(0, 250);
	if (!spindle || !repoDid || shas.length === 0) return json({});

	const ctx = createSpindleClient(spindle, event.fetch);
	const page = await queryPipelines(ctx, {
		repo: didOf(repoDid),
		commits: shas,
		limit: shas.length
	}).catch(() => null);
	// don't fail whole commit list page if we fail statuses
	if (!page) return json({});

	return json(statusesOf(page, repoDid));
};
