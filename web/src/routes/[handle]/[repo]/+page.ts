import { settle } from "$lib/api/load";
import { loadRepoIndex } from "$lib/api/repoIndex";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	return settle(await loadRepoIndex(event, parent));
};
