import { browser } from "$app/env";
import { stream } from "#lib/api/load.ts";
import { isDid } from "@atcute/lexicons/syntax";
import { createBobbinClient } from "#lib/api/client.ts";
import { repoSyncing } from "#lib/api/repo.ts";
import { getRepoView } from "#lib/api/repoView.ts";
import type { LayoutLoad } from "./$types";

// kit reuses the layout data object across tab switches
const seen = new WeakSet<object>();

export const load: LayoutLoad = async (event) => {
	const { data } = event;
	void event.url.pathname;
	if (!browser || !seen.has(data)) {
		seen.add(data);
		return data;
	}
	const { publicConfig, auth } = await event.parent();
	const repo = Promise.resolve(data.repo);
	const viewer = auth && isDid(auth.did) ? auth.did : undefined;
	const counts = repo
		.then(({ ownerDid, name, private: isPrivate }) =>
			getRepoView(publicConfig.bobbinUrl, event.fetch, {
				owner: ownerDid,
				name,
				...(isPrivate && { viewer })
			})
		)
		.then((view) => ("redirect" in view ? data.counts : view.counts))
		.catch(() => data.counts);
	const ctx = createBobbinClient({ serviceUrl: publicConfig.bobbinUrl, fetch: event.fetch });
	return {
		...data,
		counts: stream(counts),
		syncing: stream(repo.then((resolved) => repoSyncing(ctx, resolved, viewer)))
	};
};
