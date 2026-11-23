import { browser } from "$app/env";
import { stream } from "#lib/api/load.ts";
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
	const { publicConfig } = await event.parent();
	const counts = Promise.resolve(data.repo)
		.then(({ ownerDid, name }) =>
			getRepoView(publicConfig.bobbinUrl, event.fetch, { owner: ownerDid, name })
		)
		.then((view) => ("redirect" in view ? data.counts : view.counts))
		.catch(() => data.counts);
	return { ...data, counts: stream(counts) };
};
