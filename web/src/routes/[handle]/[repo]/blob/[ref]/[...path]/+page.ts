import { error } from "@sveltejs/kit";
import { browser } from "$app/environment";
import { hasTextView, loadRepoBlob, type RepoBlobView } from "$lib/api/blob";
import { stream } from "$lib/api/load";
import { pierreFileOptions } from "$lib/components/repo/pierre";
import { baseName } from "$lib/components/repo/urls";
import type { PageLoad } from "./$types";

export interface BlobContent extends RepoBlobView {
	prerenderedHTML?: string;
}

// the ref is a single encoded segment, `feature/x` arrives intact. the
// rest param is already the path as git knows it
export const load: PageLoad = async (event) => {
	// no path means the knot would 400 on the empty path, 404 instead
	if (event.params.path === "") error(404, "Not found");
	const parent = await event.parent();

	const blobPromise = loadRepoBlob(event, parent, event.params.ref, event.params.path).then(
		async (blob): Promise<BlobContent> => {
			let prerenderedHTML: string | undefined;
			if (
				!browser &&
				blob.contents !== null &&
				!blob.fileTooLarge &&
				hasTextView(blob.kind) &&
				blob.defaultView === "code"
			) {
				const { preloadFile } = await import("@pierre/diffs/ssr");
				const prerendered = await preloadFile({
					file: { name: baseName(blob.path), contents: blob.contents },
					options: pierreFileOptions(false)
				});
				prerenderedHTML = prerendered.prerenderedHTML;
			}
			return { ...blob, prerenderedHTML };
		}
	);

	return {
		ref: event.params.ref,
		path: event.params.path,
		blob: stream(blobPromise)
	};
};
