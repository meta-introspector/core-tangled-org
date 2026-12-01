import { error } from "@sveltejs/kit";
import { settle, stream } from "#lib/api/load.ts";
import {
	getPipeline,
	spindleReader,
	toPipelineSummary,
	SpindleSignIn,
	SPINDLE_IN_BROWSER
} from "#lib/api/spindle.ts";
import type { PageLoad } from "./$types";
import type { Did } from "@atcute/lexicons";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	event.depends(SPINDLE_IN_BROWSER);

	const loaded = repo.then(async (repo) => {
		const { spindle, repoDid } = repo;
		if (!spindle || !repoDid) error(404, "This repo has no spindle");

		const ctx = await spindleReader(spindle, repo, event.fetch).catch((cause) => {
			if (cause instanceof SpindleSignIn) error(401, cause.message);
			error(404, `Could not load pipeline ${event.params.pipeline} from ${spindle}`);
		});
		if (!ctx) return null;

		const result = await getPipeline(ctx, {
			repo: repoDid as Did,
			pipeline: event.params.pipeline
		}).catch(() => {
			error(404, `Could not load pipeline ${event.params.pipeline} from ${spindle}`);
		});

		if (result.repo !== repoDid) error(404, "Pipeline belongs to another repo");

		const pipeline = toPipelineSummary(result, repoDid);
		const workflow = pipeline.workflows.find((each) => each.name === event.params.workflow);
		if (!workflow) error(404, `No workflow named ${event.params.workflow} in this run`);

		return { spindle, pipeline, workflow };
	});

	return settle({
		spindleInBrowser: stream(loaded.then((run) => run === null)),
		spindle: stream(loaded.then((run) => run?.spindle ?? null)),
		pipeline: stream(loaded.then((run) => run?.pipeline ?? null)),
		workflow: stream(loaded.then((run) => run?.workflow ?? null))
	});
};
