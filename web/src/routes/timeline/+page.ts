import { createBobbinClient } from "$lib/api/client";
import { loadFeed, loadTrendingRepos } from "$lib/components/timeline/load";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const followingOnly = event.url.searchParams.get("following") === "true";

	return {
		feed: loadFeed({ ctx, followingOnly }),
		trending: loadTrendingRepos(ctx)
	};
};
