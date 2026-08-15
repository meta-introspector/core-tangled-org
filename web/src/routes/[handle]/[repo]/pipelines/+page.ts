import { createSpindleClient, queryPipelines, toPipelineSummary } from "$lib/api/spindle";
import { createBobbinClient } from "$lib/api/client";
import { resolveForkRepoLabels } from "$lib/api/repo";
import { matchesQuery, type PipelineFilter } from "$lib/components/repo/pipelines/pipeline";
import type { PipelineSummary } from "$lib/components/repo/types";
import type { Did } from "@atcute/lexicons";
import type { PageLoad } from "./$types";

// the appview only offers these two, a manual run still shows up under "all"
const FILTERS = ["all", "push", "pull_request"] as const satisfies readonly PipelineFilter[];

// same page size as the appview's pipelines tab
const PIPELINE_LIMIT = 30;

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const requested = event.url.searchParams.get("trigger");
	const filter: PipelineFilter = FILTERS.find((candidate) => candidate === requested) ?? "all";
	const query = event.url.searchParams.get("q") ?? "";

	const noPipelines: PipelineSummary[] = [];
	const noSpindleError: string | null = null;
	const empty = {
		filter,
		query,
		pipelines: noPipelines,
		forkLabels: Promise.resolve({}),
		total: 0,
		// the setup steps only make sense on the plain unfiltered view, otherwise
		// an empty result reads as "nothing matched"
		filtered: filter !== "all" || query !== "",
		spindleError: noSpindleError
	};

	const { spindle, repoDid } = parent.repo;

	if (!spindle || !repoDid) return empty;

	const ctx = createSpindleClient(spindle, event.fetch);

	let page;
	try {
		// SAFETY: repoDid is the repo record's own did, minted and served by bobbin.
		page = await queryPipelines(ctx, {
			repo: repoDid as Did,
			kinds: filter === "all" ? undefined : [filter],
			limit: PIPELINE_LIMIT
		});
	} catch {
		// a spindle that is down or slow shouldn't take out the tab, say so instead
		return { ...empty, spindleError: `Could not reach ${spindle}` };
	}

	// the lexicon says pipelines is required, but the spindle sends null for an
	// empty result
	const pipelines = (page.pipelines ?? [])
		// a spindle answering for a different repo is misconfigured or lying
		.filter((pipeline) => pipeline.repo === repoDid)
		.map((pipeline) => toPipelineSummary(pipeline, repoDid))
		.filter((pipeline) => matchesQuery(pipeline, query));

	const forkDids = [
		...new Set(
			pipelines.flatMap((pipeline) =>
				pipeline.trigger.kind === "pull_request" && pipeline.trigger.sourceRepo
					? [pipeline.trigger.sourceRepo]
					: []
			)
		)
	];
	// fork labels stream in behind the list, cards show a skeleton until bobbin
	// answers. a failed resolve leaves the bare branch
	const forkLabels =
		forkDids.length > 0
			? resolveForkRepoLabels(
					createBobbinClient({
						serviceUrl: parent.publicConfig.bobbinUrl,
						fetch: event.fetch
					}),
					forkDids
				).catch(() => ({}))
			: Promise.resolve({});

	return {
		filter,
		query,
		pipelines,
		forkLabels,
		// the spindle counts every run matching the tab, the query narrows here
		total: query === "" ? page.total : pipelines.length,
		filtered: page.total > 0 || filter !== "all" || query !== "",
		spindleError: null
	};
};
