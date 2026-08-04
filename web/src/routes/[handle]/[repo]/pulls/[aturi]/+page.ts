import { error, redirect } from "@sveltejs/kit";
import { pullHref } from "$lib/api/pullRoute";
import type { PageLoad } from "./$types";

// every diff lives under a version segment, so the bare pull url picks one
export const load: PageLoad = (event) => {
	const uri = decodeURIComponent(event.params.aturi);

	if (!uri.startsWith("at://")) error(404, "Pull request not found");

	redirect(307, pullHref(`${event.params.handle}/${event.params.repo}`, uri, "latest"));
};
