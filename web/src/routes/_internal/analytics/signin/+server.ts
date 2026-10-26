import { isDid } from "@atcute/lexicons/syntax";
import { CURRENT_DID_KEY } from "#lib/auth/accounts.ts";
import { getConfig } from "#lib/server/config.ts";
import { capture } from "#lib/server/posthog.ts";
import type { RequestHandler } from "./$types";

// the browser finishes the oauth exchange, so it reports the sign-in here and the
// server sends it on to posthog, keeping the key off the client. the did comes from
// the cookie sign-in just set
export const POST: RequestHandler = async ({ cookies, request, url, platform }) => {
	const did = cookies.get(CURRENT_DID_KEY);
	const sameOrigin =
		request.headers.get("sec-fetch-site") === "same-origin" ||
		request.headers.get("origin") === url.origin;
	if (!sameOrigin || !did || !isDid(did)) return new Response(null, { status: 400 });

	await capture(getConfig(platform), "signin", did);
	return new Response(null, { status: 204 });
};
