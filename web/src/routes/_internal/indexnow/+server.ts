import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import { submitToIndexNow, DEFAULT_INDEXNOW_HOST } from "#lib/server/indexnow.ts";
import { CURRENT_DID_KEY } from "#lib/auth/accounts.ts";

/**
 * Internal proxy endpoint for IndexNow pings.
 * Guards:
 * 1. Require same-origin call or an active authenticated session (CURRENT_DID_KEY / authorization).
 * 2. Strict URL validation: every URL must strictly belong to https://tangled.org/ (prevent SSRF & relay).
 */
export const POST: RequestHandler = async (event) => {
	const did = event.cookies.get(CURRENT_DID_KEY);
	const authHeader = event.request.headers.get("authorization");
	const secFetchSite = event.request.headers.get("sec-fetch-site");
	const origin = event.request.headers.get("origin");
	const allowedOrigin = `https://${DEFAULT_INDEXNOW_HOST}`;
	const isSameOrigin =
		secFetchSite === "same-origin" || (origin !== null && origin === allowedOrigin);

	if (!did && !authHeader && !isSameOrigin) {
		return json({ error: "unauthorized" }, { status: 401 });
	}

	let body: { urls?: string[] | string };
	try {
		body = await event.request.json();
	} catch {
		return json({ error: "invalid json payload" }, { status: 400 });
	}

	const rawUrls = Array.isArray(body.urls)
		? body.urls
		: typeof body.urls === "string"
			? [body.urls]
			: [];

	if (rawUrls.length === 0) {
		return json({ error: "missing urls" }, { status: 400 });
	}

	const validatedUrls: string[] = [];
	for (const raw of rawUrls) {
		if (typeof raw !== "string") continue;
		const trimmed = raw.trim();
		try {
			const parsed = new URL(trimmed, allowedOrigin);
			if (parsed.origin !== allowedOrigin) {
				return json(
					{
						error: `invalid url domain: ${parsed.origin}. Only ${allowedOrigin} is permitted.`
					},
					{ status: 400 }
				);
			}
			validatedUrls.push(parsed.href);
		} catch {
			return json({ error: `malformed url: ${trimmed}` }, { status: 400 });
		}
	}

	if (validatedUrls.length === 0) {
		return json({ error: "no valid urls found" }, { status: 400 });
	}

	const result = await submitToIndexNow(validatedUrls);
	return json(result);
};
