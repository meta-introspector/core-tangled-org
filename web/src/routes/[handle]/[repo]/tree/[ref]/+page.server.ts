import { early, settle } from "#lib/api/load.ts";
import { LiveDependency } from "#lib/live/keys.ts";
import { loadRepoIndex } from "#lib/server/repoIndex.ts";
import type { PageServerLoad } from "./$types";

// the ref is a single encoded segment, so `feature/x` arrives here intact
export const load: PageServerLoad = async (event) => {
	event.depends(LiveDependency.refs);
	const parent = await event.parent();
	const index = loadRepoIndex(parent, event.params.ref, { requireRef: true });
	await early(event, index.content);
	return settle(index, event);
};
