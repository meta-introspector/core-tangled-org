import { error } from "@sveltejs/kit";
import { early, settle, stream } from "#lib/api/load.ts";
import { highlightedInPage } from "#lib/components/repo/pierre.ts";
import { loadRepoBlob } from "#lib/server/blob.ts";
import type { PageServerLoad } from "./$types";

// the ref is a single encoded segment, `feature/x` arrives intact. the
// rest param is already the path as git knows it
export const load: PageServerLoad = async (event) => {
	// no path means the knot would 400 on the empty path, 404 instead
	if (event.params.path === "") error(404, "Not found");
	const parent = await event.parent();

	// client navs skip the page render and have no markup to read the text back from
	const blob = stream(
		loadRepoBlob(event, parent, event.params.ref, event.params.path).then((view) =>
			event.isDataRequest ? view : highlightedInPage(view)
		)
	);
	await early(event, blob);

	return settle(
		{
			ref: event.params.ref,
			path: event.params.path,
			blob
		},
		event
	);
};
