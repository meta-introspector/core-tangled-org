import type * as QueryPipelines from "#lib/api/lexicons/types/org/tangled/ci/queryPipelines.ts";
import { queryPipelines, spindleReader, toPipelineSummary } from "#lib/api/spindle.ts";
import { didOf } from "#lib/api/syntax.ts";
import type { PipelineSummary, RepoInfo } from "#lib/components/repo/types.ts";

export type CommitStatuses = Record<string, PipelineSummary>;

export const statusesOf = (page: QueryPipelines.$output, repoDid: string): CommitStatuses => {
	const statuses: CommitStatuses = {};
	// lexicon requires pipelines, spindle can send null when empty
	for (const pipeline of page.pipelines ?? []) {
		if (pipeline.repo !== repoDid) continue;
		const summary = toPipelineSummary(pipeline, repoDid);
		// spindle sends newest first and queryPipelines doesn't promise order
		statuses[summary.sha] ??= summary;
	}
	return statuses;
};

const privateStatuses = async (
	repo: RepoInfo,
	shas: string[],
	signal?: AbortSignal
): Promise<CommitStatuses> => {
	const reader = await spindleReader(repo.spindle!, repo, fetch);
	if (!reader || !repo.repoDid) return {};
	const page = await queryPipelines(
		reader,
		{ repo: didOf(repo.repoDid), commits: shas, limit: shas.length },
		{ signal }
	);
	return statusesOf(page, repo.repoDid);
};

export const fetchCommitStatuses = async (
	repo: RepoInfo,
	shas: string[],
	signal?: AbortSignal
): Promise<CommitStatuses> => {
	const unique = [...new Set(shas)].slice(0, 250);
	if (repo.private) return privateStatuses(repo, unique, signal);
	const params = new URLSearchParams();
	for (const sha of unique) params.append("sha", sha);
	const path = `/${encodeURIComponent(repo.ownerHandle)}/${encodeURIComponent(repo.name)}/commit-statuses?${params}`;
	const response = await fetch(path, { signal });
	if (!response.ok) throw new Error(`commit statuses returned ${response.status}`);
	return response.json() as Promise<CommitStatuses>;
};
