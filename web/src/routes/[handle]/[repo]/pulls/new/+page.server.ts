import { requireAuth } from "#lib/auth/guards.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = (event) => {
	requireAuth(event);
};
