import { json } from "@sveltejs/kit";
import { createSpindleClient, queryPipelines, toPipelineSummary } from "$lib/api/spindle";
import { resolveRepoFromParams } from "$lib/server/repo";
import type { CommitStatuses } from "$lib/api/commitStatuses";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = async (event) => {
	const { view } = await resolveRepoFromParams(event);
	const { spindle, repoDid } = view.value;

	const shas = [...new Set(event.url.searchParams.getAll("sha"))].slice(0, 250);
	if (!spindle || !repoDid || shas.length === 0) return json({});

	const ctx = createSpindleClient(spindle, event.fetch);
	const page = await queryPipelines(ctx, {
		repo: repoDid,
		commits: shas,
		limit: shas.length
	}).catch(() => null);
	// a failed status lookup must not break the whole commit list page
	if (!page) return json({});

	const statuses: CommitStatuses = {};
	// the lexicon says pipelines is required, but the spindle sends null for an
	// empty result
	for (const pipeline of page.pipelines ?? []) {
		// a spindle that answers for a different repo is misconfigured or hostile
		if (pipeline.repo !== repoDid) continue;
		const summary = toPipelineSummary(pipeline, repoDid);
		statuses[summary.sha] = summary;
	}
	return json(statuses);
};
