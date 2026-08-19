import { createBobbinClient } from "$lib/api/client";
import { loadTimeline } from "$lib/components/timeline/load";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	return loadTimeline({ ctx, viewer: parent.auth?.did, url: event.url });
};
