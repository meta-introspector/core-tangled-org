import { requireRepoPush } from "#lib/api/access.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	requireRepoPush((await event.parent()).access);
};
