import { error } from "@sveltejs/kit";
import { blobRawUrl } from "#lib/api/gitclient.ts";
import { resolveRepoFromParams } from "#lib/server/repo.ts";
import type { RequestHandler } from "./$types";

// redirecting instead of proxying keeps repo content off our own origin, same
// as camo and avatar
export const GET: RequestHandler = async (event) => {
	const { ref, path } = event.params;

	if (path === "") error(404, "Not found");

	const { git, view } = await resolveRepoFromParams(event);

	// a branch points at a new commit after every push, so this cannot cache
	const download = event.url.searchParams.has("download") || undefined;
	const location = blobRawUrl(git, { ref, path, download });

	return new Response(null, {
		status: 302,
		headers: {
			location,
			"cache-control":
				view.value.visibility === "private" ? "private, no-store" : "public, no-cache"
		}
	});
};
