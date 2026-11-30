import { hasPrivateRepos } from "#lib/featurePreviews.ts";
import { error } from "@sveltejs/kit";
import { requireRepoAdmin } from "#lib/api/access.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	requireRepoAdmin(parent.access);
	if (parent.repo.private && !hasPrivateRepos(parent)) error(404, "Not found");
};
