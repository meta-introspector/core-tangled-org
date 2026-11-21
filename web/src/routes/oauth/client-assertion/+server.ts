import { error, json } from "@sveltejs/kit";
import {
	ClientAssertionError,
	mintClientAssertion,
	verifyDpopProof
} from "#lib/server/clientAssertion.ts";
import { getConfig } from "#lib/server/config.ts";
import { noStore, requestOrigin } from "#lib/server/github/http.ts";

export const POST = async ({ request, url, platform }) => {
	const { oauthClientKeys } = getConfig(platform);
	if (oauthClientKeys.length === 0) error(404, "Not Found");

	const origin = requestOrigin(url, request.headers);
	const site = request.headers.get("sec-fetch-site");
	if (request.headers.get("origin") !== origin || (site !== null && site !== "same-origin"))
		return json({ error: "forbidden" }, { status: 403, headers: noStore() });

	try {
		const jkt = await verifyDpopProof(request.headers.get("dpop"), origin + url.pathname);
		const body: unknown = await request.json().catch(() => null);
		const { aud, kid } = (body ?? {}) as { aud?: unknown; kid?: unknown };
		const assertion = await mintClientAssertion(oauthClientKeys, {
			clientId: `${origin}/oauth-client-metadata.json`,
			aud,
			jkt,
			kid
		});
		return json(assertion, { headers: noStore() });
	} catch (cause) {
		if (!(cause instanceof ClientAssertionError)) throw cause;
		console.warn(`[client-assertion] ${cause.message}`);
		return json(
			{ error: "invalid_request", error_description: cause.message },
			{ status: 400, headers: noStore() }
		);
	}
};
