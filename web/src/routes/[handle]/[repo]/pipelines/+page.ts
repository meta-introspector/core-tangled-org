import { createSpindleClient, queryPipelines, toPipelineSummary } from "$lib/api/spindle";
import { createBobbinClient } from "$lib/api/client";
import { resolveForkRepoLabels } from "$lib/api/repo";
import { matchesQuery, type PipelineFilter } from "$lib/components/repo/pipelines/pipeline";
import type { PipelineSummary } from "$lib/components/repo/types";
import type { Did } from "@atcute/lexicons";
import type { PageLoad } from "./$types";

// the appview offers only these two. a manual run still appears under "all"
const FILTERS = ["all", "push", "pull_request"] as const satisfies readonly PipelineFilter[];

// the same page size as the appview's pipelines tab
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
		// the setup steps are correct only on the plain unfiltered view. on a filtered
		// view an empty result means "nothing matched"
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
		// a spindle that is down or slow must not break the tab. the tab shows the fault
		return { ...empty, spindleError: `Could not reach ${spindle}` };
	}

	// the lexicon says pipelines is required, but the spindle sends null for an
	// empty result
	const pipelines = (page.pipelines ?? [])
		// a spindle that answers for a different repo is misconfigured or hostile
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
	// the fork labels arrive after the list, so a card shows a skeleton until bobbin
	// answers. a failed resolve leaves the bare branch name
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
		// the spindle counts every run in the tab, and the query narrows the list here
		total: query === "" ? page.total : pipelines.length,
		filtered: page.total > 0 || filter !== "all" || query !== "",
		spindleError: null
	};
};
