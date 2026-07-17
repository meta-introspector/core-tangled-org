import { requireAuth } from "$lib/auth/guards";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = (event) => {
	requireAuth(event);
};
