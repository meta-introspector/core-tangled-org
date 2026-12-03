import { requireAuthLoad } from "#lib/server/account.ts";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = requireAuthLoad;
