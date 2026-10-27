import { error } from "@sveltejs/kit";
import { AVATAR_DID, signedAvatarUrl } from "#lib/server/avatar.ts";
import { getConfig } from "#lib/server/config.ts";
import type { RequestHandler } from "./$types";

// half a day, the same as what the service puts on the image
const MAX_AGE = 43200;

export const GET: RequestHandler = ({ params, url }) => {
	const did = params.did;
	if (!AVATAR_DID.test(did)) error(400, "Not a did");

	const { avatarUrl, avatarSecret } = getConfig();
	if (!avatarSecret) error(404, "Avatars are not configured");

	return new Response(null, {
		status: 302,
		headers: {
			location: signedAvatarUrl(avatarUrl, avatarSecret, did, url.searchParams),
			"cache-control": `public, max-age=${MAX_AGE}`
		}
	});
};
