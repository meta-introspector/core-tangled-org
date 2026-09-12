import { settle } from "$lib/api/load";
import { repoCreationOptions } from "$lib/api/repoCreationOptions";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	return settle(await repoCreationOptions(parent, event.fetch));
};
