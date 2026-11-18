import { browser } from "$app/env";
import { createBobbinClient } from "#lib/api/client.ts";
import { stream } from "#lib/api/load.ts";
import { repoSyncing } from "#lib/api/repo.ts";
import { loadRepoCounts } from "#lib/api/repoCounts.ts";
import type { LayoutLoad } from "./$types";

// a server run gives a new data object, a reused one is a tab switch that refetches
const seen = new WeakSet<object>();

export const load: LayoutLoad = async (event) => {
	const { data } = event;
	void event.url.pathname;
	if (!browser || !seen.has(data)) {
		seen.add(data);
		return data;
	}
	const { publicConfig, auth } = await event.parent();
	const ctx = createBobbinClient({ serviceUrl: publicConfig.bobbinUrl, fetch: event.fetch });
	const repo = Promise.resolve(data.repo);
	return {
		...data,
		counts: stream(repo.then((resolved) => loadRepoCounts(ctx, resolved.repoDid))),
		syncing: stream(repo.then((resolved) => repoSyncing(ctx, resolved, auth?.did)))
	};
};
