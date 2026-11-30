import { json } from "@sveltejs/kit";
import { resolveEmailToDid } from "#lib/server/emailDid.ts";
import type { RequestHandler } from "./$types";

export const GET: RequestHandler = async ({ url, fetch, platform }) => {
	const results = await resolveEmailToDid(fetch, url.searchParams.getAll("emails"), platform);
	return json(Object.fromEntries(results), { headers: { "cache-control": "no-store" } });
};
