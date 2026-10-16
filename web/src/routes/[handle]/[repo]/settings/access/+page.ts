import { requireRepoAdmin } from "#lib/api/access.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { listCollaborators } from "#lib/api/collaborators.ts";
import { settle, stream } from "#lib/api/load.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	requireRepoAdmin(parent.access);
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	return settle({ collaborators: stream(listCollaborators(ctx, parent.repo)) });
};
