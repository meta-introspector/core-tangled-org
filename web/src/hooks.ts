import type { Reroute } from "@sveltejs/kit";

// this lets a path segment contain a raw at-uri, for example:
// `/issues/at://did:example:repo/org.tangled.repo.ticket/123`
const RAW_ATURI = /\/(pulls|issues)\/at:\/\/?([^/]+)\/([^/]+)\/([^/]+)/;

export const reroute: Reroute = ({ url }) =>
	url.pathname.replace(
		RAW_ATURI,
		(_match, section, authority, collection, rkey) =>
			`/${section}/${encodeURIComponent(`at://${authority}/${collection}/${rkey}`)}`
	);
