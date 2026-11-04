import type { BobbinContext } from "#lib/api/client.ts";
import { REPO_VIEW } from "#lib/api/descriptors.ts";
import { enrich, repoViewOf, target } from "#lib/api/enrich.ts";
import type { SearchPage } from "#lib/api/search.ts";
import { searchWithHandles, type SearchOutcome } from "#lib/api/ticketSearch.ts";
import type { RepoCardData } from "#lib/components/profile/types.ts";
import { toRepoCard } from "#lib/components/timeline/mappers.ts";

export const REPO_SEARCH_LIMIT = 30;

export interface RepoSearchPage {
	items: RepoCardData[];
	total?: number;
}

export type RepoSearchOutcome = SearchOutcome<RepoSearchPage>;

export const searchRepos = (
	ctx: BobbinContext,
	{
		q,
		viewerDid,
		offset,
		limit = REPO_SEARCH_LIMIT
	}: { q: string; viewerDid?: string; offset?: number; limit?: number }
): Promise<RepoSearchOutcome> =>
	searchWithHandles(ctx, q, async (query) => {
		const { output, data } = await enrich<SearchPage>(ctx, {
			xrpc: "org.tangled.search.query",
			params: {
				q: query,
				nsid: "org.tangled.repo.manifest",
				limit,
				...(offset ? { offset } : {})
			},
			enrich: [target(REPO_VIEW, ["hits[].uri"])],
			viewer: viewerDid
		});
		const items = output.hits.flatMap((hit) => {
			const view = repoViewOf(data, hit.uri, REPO_VIEW);
			if (!view) return [];
			const card = toRepoCard(view);
			return [{ ...card, viewerStarRkey: view.viewer ? card.viewerStarRkey : undefined }];
		});
		return { items, total: output.total };
	});
