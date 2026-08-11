import { error, redirect } from "@sveltejs/kit";
import type { PageLoad } from "./$types";

// every diff lives under a version segment, so the bare pull url picks one
export const load: PageLoad = (event) => {
	const uri = event.params.aturi;

	if (!uri.startsWith("at://")) error(404, "Pull request not found");

	redirect(307, `/${event.params.handle}/${event.params.repo}/pulls/${uri}/latest`);
};
