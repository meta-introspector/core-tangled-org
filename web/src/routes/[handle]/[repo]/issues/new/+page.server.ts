import { requireAuthLoad } from "#lib/server/account.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = requireAuthLoad;
