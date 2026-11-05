import { isRedirect } from "@sveltejs/kit";
import { early, settle, stream } from "#lib/api/load.ts";
import { loadRepoTree } from "#lib/server/repoIndex.ts";
import type { PageServerLoad } from "./$types";

const fileOnly = (cause: unknown): null => {
	if (isRedirect(cause)) return null;
	throw cause;
};

// the rest param arrives decoded and joined, so it is the path as git knows it
export const load: PageServerLoad = async (event) => {
	const parent = await event.parent();
	const tree = loadRepoTree(event, parent, event.params.ref, event.params.path);
	await early(event, tree.tree);
	return settle(
		{
			...tree,
			tree: stream(tree.tree.catch(fileOnly)),
			readmeBody: stream(tree.readmeBody.catch(fileOnly)),
			meta: {
				title: `${event.params.path} · ${event.params.repo} · Tangled`,
				description: `Viewing ${event.params.path} in ${event.params.repo} on Tangled.`
			}
		},
		event
	);
};
