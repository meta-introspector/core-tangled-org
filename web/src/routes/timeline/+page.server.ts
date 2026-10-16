import { createBobbinClient } from "#lib/api/client.ts";
import { settle } from "#lib/api/load.ts";
import { loadFeed, loadTrendingRepos } from "#lib/components/timeline/load.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const followingOnly = event.url.searchParams.get("following") === "true";

	return settle(
		{
			feed: loadFeed({ ctx, followingOnly }),
			trending: loadTrendingRepos(ctx)
		},
		event
	);
};
