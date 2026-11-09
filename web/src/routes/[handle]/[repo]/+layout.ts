import { browser } from "$app/env";
import { createBobbinClient } from "#lib/api/client.ts";
import { stream } from "#lib/api/load.ts";
import { loadRepoCounts } from "#lib/api/repoCounts.ts";
import { LiveDependency } from "#lib/live/keys.ts";
import type { LayoutLoad } from "./$types";

// the server layout skips tab switches, so its counts go stale
// a server run gives a new data object, a reused one is a tab switch that refetches
const seen = new WeakSet<object>();

export const load: LayoutLoad = async (event) => {
	const { data } = event;
	void event.url.pathname;
	event.depends(LiveDependency.counts);
	if (!browser || !seen.has(data)) {
		seen.add(data);
		return data;
	}
	const { publicConfig } = await event.parent();
	const ctx = createBobbinClient({ serviceUrl: publicConfig.bobbinUrl, fetch: event.fetch });
	return {
		...data,
		counts: stream(Promise.resolve(data.repo).then((repo) => loadRepoCounts(ctx, repo.repoDid)))
	};
};
