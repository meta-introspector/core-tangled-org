import { browser } from "$app/environment";
import { orNull, settle } from "$lib/api/load";
import { loadRepoIndex } from "$lib/api/repoIndex";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const index = await loadRepoIndex(event, parent, undefined, { importStatus: true });
	if (!browser) {
		// race the language slices so crawler html gets them without blocking ssr
		const timeout = new Promise<null>((resolve) => setTimeout(() => resolve(null), 300));
		const languages = await Promise.race([orNull(index.languages), timeout]);
		return settle({ ...index, languages: languages ?? index.languages });
	}
	return settle(index);
};
