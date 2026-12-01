import { json } from "@sveltejs/kit";
import { ClientResponseError, createBobbinClient, ok } from "#lib/api/client.ts";
import { mainSchema as createTokenSchema } from "#lib/api/lexicons/types/org/tangled/temp/viewer/createToken.ts";
import { errorMessage, httpStatusFor } from "#lib/api/load.ts";
import { getConfig } from "#lib/server/config.ts";
import { isSecureRequest, noStore, requestOrigin } from "#lib/server/github/http.ts";
import { viewerClaims, viewerCookie } from "#lib/server/viewer.ts";
import type { RequestEvent, RequestHandler } from "./$types";

// another site must not plant its own viewer in someone's browser. json can't come
// cross-site without a preflight nobody answers, and kit refuses a DELETE without it as a form
const allowed = ({ request, url }: RequestEvent) =>
	(request.headers.get("sec-fetch-site") === "same-origin" ||
		request.headers.get("origin") === requestOrigin(url, request.headers)) &&
	request.headers.get("content-type")?.split(";")[0].trim() === "application/json";

const cookieOptions = ({ request, url }: RequestEvent, maxAge: number) => ({
	httpOnly: true,
	secure: isSecureRequest(url, request.headers),
	sameSite: "lax" as const,
	path: "/",
	maxAge
});

const forbidden = () => json({ error: "forbidden" }, { status: 403, headers: noStore() });

// accepts a pds token the browser minted for bobbin's createToken
export const POST: RequestHandler = async (event) => {
	const { request, cookies, fetch } = event;
	if (!allowed(event)) return forbidden();
	const body: unknown = await request.json().catch(() => null);
	const pdsToken = (body as { token?: unknown } | null)?.token;
	if (typeof pdsToken !== "string" || !pdsToken)
		return json({ error: "missing token" }, { status: 400, headers: noStore() });

	const ctx = createBobbinClient({ serviceUrl: getConfig().bobbinUrl, fetch });
	let token: string;
	try {
		({ token } = await ok(
			ctx.xrpc.call(createTokenSchema, { headers: { authorization: `Bearer ${pdsToken}` } })
		));
	} catch (cause) {
		if (!(cause instanceof ClientResponseError)) throw cause;
		return json(
			{ error: errorMessage(cause) },
			{ status: httpStatusFor(cause), headers: noStore() }
		);
	}
	const claims = viewerClaims(token);
	if (!claims) return json({ error: "bad token" }, { status: 502, headers: noStore() });

	const maxAge = Math.floor((claims.expiresAt - Date.now()) / 1000);
	cookies.set(viewerCookie(event), token, cookieOptions(event, maxAge));
	return json(claims, { headers: noStore() });
};

export const DELETE: RequestHandler = async (event) => {
	if (!allowed(event)) return forbidden();
	event.cookies.delete(viewerCookie(event), cookieOptions(event, 0));
	return json({ ok: true }, { headers: noStore() });
};
