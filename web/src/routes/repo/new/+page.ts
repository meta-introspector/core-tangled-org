import { redirect } from "@sveltejs/kit";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	if (event.url.searchParams.has("import")) redirect(308, "/repo/migrate");
};
