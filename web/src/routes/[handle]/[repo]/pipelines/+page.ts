import { createSpindleClient, queryPipelines, toPipelineSummary } from "$lib/api/spindle";
import { createBobbinClient } from "$lib/api/client";
import { resolveForkRepoLabels } from "$lib/api/repo";
import { stream } from "$lib/api/load";
import { matchesQuery, type PipelineFilter } from "$lib/components/repo/pipelines/pipeline";
import type { PipelineSummary } from "$lib/components/repo/types";
import type { Did } from "@atcute/lexicons";
import type { PageLoad } from "./$types";

// the appview only offers these two, a manual run still shows up under "all"
const FILTERS: PipelineFilter[] = ["all", "push", "pull_request"];

// same page size as the appview's pipelines tab
const PIPELINE_LIMIT = 30;

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const requested = event.url.searchParams.get("trigger") as PipelineFilter | null;
	const filter = requested && FILTERS.includes(requested) ? requested : "all";
	const query = event.url.searchParams.get("q") ?? "";

	const queryResult = repo.then(async (repo) => {
		const { spindle, repoDid } = repo;
		if (!spindle || !repoDid) return { page: null, spindleError: null };

		const ctx = createSpindleClient(spindle, event.fetch);
		try {
			const page = await queryPipelines(ctx, {
				repo: repoDid as Did,
				kinds: filter === "all" ? undefined : [filter],
				limit: PIPELINE_LIMIT
			});
			return { page, spindleError: null };
		} catch {
			return { page: null, spindleError: `Could not reach ${spindle}` };
		}
	});

	// the lexicon says pipelines is required, but the spindle sends null for an
	// empty result
	const pipelines = Promise.all([repo, queryResult]).then(([repo, result]) => {
		const page = result.page;
		if (!page || !repo.repoDid) return [] as PipelineSummary[];
		return (
			(page.pipelines ?? [])
				// a spindle answering for a different repo is misconfigured or lying
				.filter((pipeline) => pipeline.repo === repo.repoDid)
				.map((pipeline) => toPipelineSummary(pipeline, repo.repoDid!))
				.filter((pipeline) => matchesQuery(pipeline, query))
		);
	});

	// fork labels stream in behind the list, cards show a skeleton until bobbin
	// answers. a failed resolve leaves the bare branch
	const forkLabels = pipelines
		.then((list) => {
			const forkDids = [
				...new Set(
					list.flatMap((pipeline) =>
						pipeline.trigger.kind === "pull_request" && pipeline.trigger.sourceRepo
							? [pipeline.trigger.sourceRepo]
							: []
					)
				)
			];
			return forkDids.length > 0
				? resolveForkRepoLabels(
						createBobbinClient({
							serviceUrl: parent.publicConfig.bobbinUrl,
							fetch: event.fetch
						}),
						forkDids
					).catch(() => ({}))
				: {};
		})
		.catch(() => ({}));

	// the spindle counts every run matching the tab, the query narrows here
	const total = Promise.all([queryResult, pipelines]).then(([result, list]) => {
		const page = result.page;
		if (!page) return 0;
		return query === "" ? page.total : list.length;
	});

	const filtered = queryResult.then(({ page }) => {
		if (!page) return filter !== "all" || query !== "";
		return page.total > 0 || filter !== "all" || query !== "";
	});

	const spindleError = queryResult.then(({ spindleError }) => spindleError);

	return {
		filter,
		query,
		pipelines: stream(pipelines),
		forkLabels: stream(forkLabels),
		total: stream(total),
		filtered: stream(filtered),
		spindleError: stream(spindleError)
	};
};
