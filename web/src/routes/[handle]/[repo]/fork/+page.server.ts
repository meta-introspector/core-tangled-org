import { hasPrivateRepos } from "#lib/featurePreviews.ts";
import { error } from "@sveltejs/kit";
import { requireGit } from "#lib/api/gitclient.ts";
import { requireAuth } from "#lib/server/account.ts";
import type { PageServerLoad } from "./$types";

export const load: PageServerLoad = async (event) => {
	requireAuth(event);
	const parent = await event.parent();
	const repo = await parent.repo;
	if (repo.private && !hasPrivateRepos(parent)) error(404, "Not found");
	requireGit(repo);
};
