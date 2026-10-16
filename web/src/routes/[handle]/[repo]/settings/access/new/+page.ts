import { requireRepoAdmin } from "#lib/api/access.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	requireRepoAdmin((await event.parent()).access);
};
