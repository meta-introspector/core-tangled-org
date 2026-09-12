import { createBobbinClient } from "$lib/api/client";
import { settle, stream } from "$lib/api/load";
import { availableSpindles } from "$lib/api/repoCreationTargets";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const viewerDid = parent.auth?.did;
	if (!viewerDid) return { spindles: [] };

	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});
	return settle({ spindles: stream(availableSpindles(ctx, viewerDid).catch(() => [])) });
};
