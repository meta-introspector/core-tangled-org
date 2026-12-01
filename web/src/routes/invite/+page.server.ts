import { requireAuth } from "#lib/server/account.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = (event) => {
	requireAuth(event);
};
