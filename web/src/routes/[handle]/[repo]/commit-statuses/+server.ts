import { json } from "@sveltejs/kit";
import { createSpindleClient, queryPipelines, toPipelineSummary } from "#lib/api/spindle.ts";
import { tryHostForKnot } from "#lib/api/_request.ts";
import { didOf } from "#lib/api/syntax.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
import type { RequestHandler } from "./$types";
import { didFromUri } from "#lib/api/index.ts";

export const GET: RequestHandler = async (event) => {
	const { view } = await resolveRepoFromParams(event);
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

	const statuses: CommitStatuses = {};
	// the lexicon says pipelines is required, but the spindle sends null for an
	// empty result
	for (const pipeline of page.pipelines ?? []) {
		// a spindle answering for another repo is misconfigured or lying
		if (pipeline.repo !== repoDid) continue;
		const summary = toPipelineSummary(pipeline, repoDid);
		// NOTE: a commit can have several runs; this keeps the first, which is the newest only
		// because spindles return newest first. org.tangled.ci.queryPipelines doesn't promise that.
		statuses[summary.sha] ??= summary;
	}
	return json(statuses);
};
