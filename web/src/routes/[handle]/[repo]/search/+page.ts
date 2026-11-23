import { error } from "@sveltejs/kit";
import { requireGit } from "#lib/api/gitclient.ts";
import type { PageLoad } from "./$types";

// the search itself is client-side
export const load: PageLoad = async (event) => {
	const repo = await (await event.parent()).repo;
	if (repo.private !== false) error(404, "Not found");
	requireGit(repo);
	return { query: event.url.searchParams.get("q") ?? "", meta: { noindex: true } };
};
