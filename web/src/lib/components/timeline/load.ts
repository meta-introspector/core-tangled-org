import { jsonGet } from "#lib/api/_request.ts";
import { getTrending } from "#lib/api/profile.ts";
import { toRepoCard } from "#lib/components/timeline/mappers.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import type * as OrgTangledFeedGetTimeline from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

const PAGE_LIMIT = 50;

export interface LoadFeedOptions {
	ctx: BobbinContext;
	followingOnly: boolean;
}

// shared by /timeline and the signed-in homescreen at /
export const loadFeed = async ({ ctx, followingOnly }: LoadFeedOptions) => {
	try {
		const { feed } = await jsonGet<OrgTangledFeedGetTimeline.$output>(
			ctx,
			"org.tangled.feed.getTimeline",
			{ followingOnly, limit: PAGE_LIMIT }
		);
		return feed;
	} catch {
		return [];
	}
};

export const loadTrendingRepos = async (ctx: BobbinContext) => {
	try {
		const trending = await getTrending(ctx);
		return trending.repos.map(toRepoCard);
	} catch {
		return [];
	}
};
