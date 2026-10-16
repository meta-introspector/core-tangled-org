import { settle } from "#lib/api/load.ts";
import { loadRepoTree } from "#lib/server/repoIndex.ts";
import type { PageServerLoad } from "./$types";

// the rest param arrives decoded and joined, so it is the path as git knows it
export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const tree = loadRepoTree(event, parent, event.params.ref, event.params.path);
	// a file path redirects to its blob page, and client nav only follows a redirect the load throws itself
	await tree.tree;
	return settle(
		{
			...tree,
			meta: {
				title: `${event.params.path} · ${event.params.repo} · Tangled`,
				description: `Viewing ${event.params.path} in ${event.params.repo} on Tangled.`
			}
		},
		event
	);
};
