import { error } from "@sveltejs/kit";
import { loadCompose } from "$lib/api/pullCompose";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	if (!parent.repo.repoDid) error(404, "This repository has not been indexed yet");

	return loadCompose({
		config: parent.publicConfig,
		repo: parent.repo,
		viewer: parent.auth,
		params: event.url.searchParams,
		fetch: event.fetch
	});
};
