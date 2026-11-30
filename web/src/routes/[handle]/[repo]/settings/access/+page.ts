import { hasPrivateRepos } from "#lib/featurePreviews.ts";
import { error } from "@sveltejs/kit";
import { requireRepoAdmin } from "#lib/api/access.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { listCollaborators } from "#lib/api/collaborators.ts";
import { settle, stream } from "#lib/api/load.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	requireRepoAdmin(parent.access);
	if (parent.repo.private && !hasPrivateRepos(parent)) error(404, "Not found");
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	return settle({ collaborators: stream(listCollaborators(ctx, parent.repo)) });
};
