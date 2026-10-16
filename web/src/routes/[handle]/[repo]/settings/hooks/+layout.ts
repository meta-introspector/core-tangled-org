import { requireRepoAdmin } from "#lib/api/access.ts";
import type { LayoutLoad } from "./$types";

export const load: LayoutLoad = async (event) => {
	requireRepoAdmin((await event.parent()).access);
};
