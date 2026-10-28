import { createBobbinClient } from "#lib/api/client.ts";
import { settle, stream } from "#lib/api/load.ts";
import { REPO_SEARCH_LIMIT, searchRepos } from "#lib/components/search/repoSearch.ts";
import { offsetFor, pageParam } from "#lib/pagination.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const query = event.url.searchParams.get("q") ?? "";
	const type = event.url.searchParams.get("type") === "code" ? "code" : "repo";
	const q = query.trim();
	const page = pageParam(event.url);
	if (type === "code" || !q) return { query, type, page, repos: null };

	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	const repos = stream(
		searchRepos(ctx, {
			q,
			viewerDid: parent.auth?.did,
			offset: offsetFor(page, REPO_SEARCH_LIMIT)
		})
	);
	return settle({ query, type, page, repos });
};
