import { orNull, settle } from "#lib/api/load.ts";
import { LiveDependency } from "#lib/live/keys.ts";
import { loadRepoIndex } from "#lib/server/repoIndex.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = async (event) => {
	event.depends(LiveDependency.refs);
	const parent = await event.parent();
	const index = loadRepoIndex(parent, undefined, { importStatus: true });
	if (!event.isDataRequest) {
		// race the language slices so crawler html gets them without blocking ssr
		const timeout = new Promise<null>((resolve) => setTimeout(() => resolve(null), 300));
		const languages = await Promise.race([orNull(index.languages), timeout]);
		return settle({ ...index, languages: languages ?? index.languages }, event);
	}
	return settle(index, event);
};
