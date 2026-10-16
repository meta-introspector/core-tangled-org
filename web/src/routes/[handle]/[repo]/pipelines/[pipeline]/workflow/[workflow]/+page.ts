import { error } from "@sveltejs/kit";
import { settle, stream } from "#lib/api/load.ts";
import { createSpindleClient, getPipeline, toPipelineSummary } from "#lib/api/spindle.ts";
import type { PageLoad } from "./$types";
import type { Did } from "@atcute/lexicons";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);

	const loaded = repo.then(async (repo) => {
		const { spindle, repoDid } = repo;
		if (!spindle || !repoDid) error(404, "This repo has no spindle");

		const ctx = createSpindleClient(spindle, event.fetch);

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
		spindle: stream(loaded.then((l) => l.spindle)),
		pipeline: stream(loaded.then((l) => l.pipeline)),
		workflow: stream(loaded.then((l) => l.workflow))
	});
};
