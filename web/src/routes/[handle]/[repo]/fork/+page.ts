import { settle } from "$lib/api/load";
import { repoCreationOptions } from "$lib/api/repoCreationOptions";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const handle = decodeURIComponent(event.params.handle ?? "");
	const repo = decodeURIComponent(event.params.repo ?? "");
	return settle({
		...(await repoCreationOptions(parent, event.fetch)),
		meta: { noindex: true, title: `Fork · ${handle}/${repo}` }
	});
};
