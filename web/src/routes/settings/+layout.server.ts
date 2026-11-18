import { requireAuth } from "#lib/server/account.ts";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = (event) => {
	requireAuth(event);
};
