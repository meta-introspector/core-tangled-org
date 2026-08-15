import { error } from "@sveltejs/kit";
import { createSpindleClient, getPipeline, toPipelineSummary } from "$lib/api/spindle";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const { spindle, repoDid } = parent.repo;

	if (!spindle || !repoDid) error(404, "This repo has no spindle");

	const ctx = createSpindleClient(spindle, event.fetch);

	const result = await getPipeline(ctx, { pipeline: event.params.pipeline }).catch(() => {
		// an unknown id, or a spindle that does not answer, is a 404 for this page
		error(404, `Could not load pipeline ${event.params.pipeline} from ${spindle}`);
	});

	// a spindle that answers for a different repo is invalid
	if (result.repo !== repoDid) error(404, "Pipeline belongs to another repo");

	const pipeline = toPipelineSummary(result, repoDid);
	const workflow = pipeline.workflows.find((each) => each.name === event.params.workflow);
	if (!workflow) error(404, `No workflow named ${event.params.workflow} in this run`);

	return { spindle, pipeline, workflow };
};
