import { requireGit } from "#lib/api/gitclient.ts";
import type { PageLoad } from "./$types";

// the search itself is client-side
export const load: PageLoad = async (event) => {
	requireGit(await (await event.parent()).repo);
	return { query: event.url.searchParams.get("q") ?? "", meta: { noindex: true } };
};
