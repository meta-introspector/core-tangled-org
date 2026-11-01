import { error, redirect } from "@sveltejs/kit";
import { isRecordKey } from "@atcute/lexicons/syntax";
import type { PageLoad } from "./$types";

// every diff lives under a version segment, so the bare pull url picks one
export const load: PageLoad = async (event) => {
	const rkey = event.params.rkey;

	if (!isRecordKey(rkey)) error(404, "Pull request not found");

	await event.parent();
	redirect(
		307,
		`/${event.params.handle}/${event.params.repo}/pulls/${rkey}/latest${event.url.search}`
	);
};
