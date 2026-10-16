import { requireGit } from "$lib/api/gitclient";
import { requireAuth } from "$lib/auth/guards";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = async (event) => {
	requireAuth(event);
	requireGit(await (await event.parent()).repo);
};
