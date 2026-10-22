import { jsonGet } from "#lib/api/_request.ts";
import { httpStatusFor } from "#lib/api/load.ts";
import { getTrending } from "#lib/api/profile.ts";
import type { Auth } from "#lib/auth.svelte.ts";
import { toRepoCard } from "#lib/components/timeline/mappers.ts";
import { createBobbinClient, type BobbinContext } from "#lib/api/client.ts";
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
	} catch (cause) {
		// a 401 has to throw, or an expired login reads as an empty feed
		if (httpStatusFor(cause) === 401) throw cause;
		return [];
	}
};

// the agent only exists in the browser, so this can't run in a server load
export const loadFollowingFeed = async (auth: Auth, bobbinUrl: string) => {
	const did = auth.currentDid;
	if (!did) return [];
	const agent = auth.agent ?? (await auth.agentFor(did, { relogin: false }));
	return loadFeed({
		ctx: createBobbinClient({ serviceUrl: bobbinUrl, agent }),
		followingOnly: true
	});
};

export const loadTrendingRepos = async (ctx: BobbinContext) => {
	try {
		const trending = await getTrending(ctx);
		return trending.repos.map(toRepoCard);
	} catch {
		return [];
	}
};
