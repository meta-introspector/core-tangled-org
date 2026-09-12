import { error } from "@sveltejs/kit";
import { loadRepoBlob, type RepoBlobView } from "$lib/api/blob";
import { settle, stream } from "$lib/api/load";
import { prerenderFile } from "$lib/components/repo/pierre";
import { baseName } from "$lib/components/repo/urls";
import type { PageLoad } from "./$types";

// the ref is a single encoded segment, `feature/x` arrives intact. the
// rest param is already the path as git knows it
export const load: PageLoad = async (event) => {
	// no path means the knot would 400 on the empty path, 404 instead
	if (event.params.path === "") error(404, "Not found");
	const parent = await event.parent();

	const blobPromise = loadRepoBlob(event, parent, event.params.ref, event.params.path).then(
		async (blob): Promise<RepoBlobView> => {
			const prerenderedHTML =
				blob.defaultView === "code"
					? await prerenderFile(baseName(blob.path), blob.contents)
					: undefined;
			return { ...blob, prerenderedHTML };
		}
	);

	return settle({
		ref: event.params.ref,
		path: event.params.path,
		blob: stream(blobPromise)
	});
};
