import { requireGit } from "#lib/api/gitclient.ts";
import { requireAuth } from "#lib/server/account.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = async (event) => {
	requireAuth(event);
	requireGit(await (await event.parent()).repo);
};
