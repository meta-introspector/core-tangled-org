import { early, settle } from "$lib/api/load";
import { loadRepoTree } from "$lib/server/repoIndex";
import type { PageServerLoad } from "./$types";

// the rest param arrives decoded and joined, so it is the path as git knows it
export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const tree = loadRepoTree(event, parent, event.params.ref, event.params.path);
	await early(event, tree.tree);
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
