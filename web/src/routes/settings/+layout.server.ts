import { requireAuth } from "#lib/auth/guards.ts";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = (event) => {
	requireAuth(event);
};
