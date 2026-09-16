import { redirect } from "@sveltejs/kit";
import { repoCreationOptions } from "$lib/api/repoCreationOptions";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	if (event.url.searchParams.has("import")) redirect(308, "/repo/migrate");
	return repoCreationOptions(await event.parent(), event.fetch);
};
