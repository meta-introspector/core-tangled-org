import {
	queryPipelines,
	spindleReader,
	toPipelineSummary,
	triggersOf,
	SpindleSignIn,
	SPINDLE_IN_BROWSER
} from "#lib/api/spindle.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { resolveForkRepoLabels } from "#lib/api/repo.ts";
import { settle, stream } from "#lib/api/load.ts";
import {
	aggregateStatus,
	matchesQuery,
	type PipelineFilter
} from "#lib/components/repo/pipelines/pipeline.ts";
import type { PipelineSummary } from "#lib/components/repo/types.ts";
import { pageCount, pageParam } from "#lib/pagination.ts";
import { ClientResponseError } from "@atcute/client";
import type { Did } from "@atcute/lexicons";
import type { PageLoad } from "./$types";

const FILTERS: PipelineFilter[] = ["all", "push", "pull_request", "manual"];

const PIPELINE_LIMIT = 30;
const MAX_FETCH = 250;

const spindleErrorOf = (cause: unknown, spindle: string): string => {
	if (cause instanceof SpindleSignIn) return cause.message;
	if (!(cause instanceof ClientResponseError)) return `Could not reach ${spindle}`;
	if (cause.error === "RepoNotFound") return `${spindle} has not indexed this repository yet`;
	return `${spindle} couldn't list this repository's pipelines`;
};

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const repo = Promise.resolve(parent.repo);
	const requested = event.url.searchParams.get("trigger") as PipelineFilter | null;
	const filter = requested && FILTERS.includes(requested) ? requested : "all";
	const query = event.url.searchParams.get("q") ?? "";
	const page = pageParam(event.url);
	// spindle queryPipelines has no offset and caps at 250, so fetch up to the requested page
	const fetchLimit = Math.min(MAX_FETCH, page * PIPELINE_LIMIT);

	event.depends(SPINDLE_IN_BROWSER);
	const queryResult = repo.then(async (repo) => {
		const { spindle, repoDid } = repo;
		if (!spindle || !repoDid) return { page: null, spindleError: null, inBrowser: false };

		try {
			const ctx = await spindleReader(spindle, repo, event.fetch);
			if (!ctx) return { page: null, spindleError: null, inBrowser: true };
			const spindlePage = await queryPipelines(ctx, {
				repo: repoDid as Did,
				triggers: triggersOf(filter),
				limit: fetchLimit
			});
			return { page: spindlePage, spindleError: null, inBrowser: false };
		} catch (cause) {
			return { page: null, spindleError: spindleErrorOf(cause, spindle), inBrowser: false };
		}
	});

	// the lexicon says pipelines is required, but the spindle sends null for an
	// empty result
	const fetched = Promise.all([repo, queryResult]).then(([repo, result]) => {
		const resultPage = result.page;
		if (!resultPage || !repo.repoDid) return [] as PipelineSummary[];
		return (
			(resultPage.pipelines ?? [])
				// a spindle answering for a different repo is misconfigured or lying
				.filter((pipeline) => pipeline.repo === repo.repoDid)
				.map((pipeline) => toPipelineSummary(pipeline, repo.repoDid!))
		);
	});

	const blocked = fetched.then((list) =>
		list.filter((pipeline) => aggregateStatus(pipeline) === "blocked")
	);

	const pipelines = fetched.then((list) =>
		list.filter(
			(pipeline) => aggregateStatus(pipeline) !== "blocked" && matchesQuery(pipeline, query)
		)
	);

	const shown = pipelines.then((list) => {
		const start = (page - 1) * PIPELINE_LIMIT;
		return list.slice(start, start + PIPELINE_LIMIT);
	});

	const forkLabels = shown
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
	const total = Promise.all([queryResult, pipelines, blocked]).then(([result, list, blocked]) => {
		const resultPage = result.page;
		if (!resultPage) return 0;
		return query === "" ? Math.max(0, resultPage.total - blocked.length) : list.length;
	});

	const pages = total.then((t) =>
		Math.min(Math.floor(MAX_FETCH / PIPELINE_LIMIT), pageCount(t, PIPELINE_LIMIT))
	);

	const filtered = Promise.all([queryResult, blocked]).then(([{ page }, blocked]) => {
		if (!page) return filter !== "all" || query !== "";
		return page.total - blocked.length > 0 || filter !== "all" || query !== "";
	});

	const spindleError = queryResult.then(({ spindleError }) => spindleError);
	const spindleInBrowser = queryResult.then(({ inBrowser }) => inBrowser);

	return settle({
		filter,
		query,
		page,
		pageCount: stream(pages),
		pipelines: stream(shown),
		forkLabels: stream(forkLabels),
		total: stream(total),
		filtered: stream(filtered),
		spindleError: stream(spindleError),
		spindleInBrowser: stream(spindleInBrowser)
	});
};
