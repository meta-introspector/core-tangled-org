import { createBobbinClient } from "#lib/api/client.ts";
import { settle } from "#lib/api/load.ts";
import { loadAnnouncements, loadFeed, loadTrendingRepos } from "#lib/components/timeline/load.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const viewer = parent.auth?.did;
	const followingOnly = event.url.searchParams.get("following") === "true" && Boolean(viewer);

	return settle(
		{
			// following loads in the browser, it needs the viewer's agent
			feed: followingOnly ? undefined : loadFeed({ ctx, followingOnly, viewer }),
			trending: loadTrendingRepos(ctx),
			announcements: loadAnnouncements(event.fetch)
		},
		event
	);
};
