import { error, redirect } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { resolveAtPath } from "#lib/server/atUri.ts";
import { getConfig } from "#lib/server/config.ts";
import type { PageServerLoad } from "./$types";

export const trailingSlash = "ignore";

export const load: PageServerLoad = async ({ url, fetch, platform }) => {
	const ctx = createBobbinClient({
		serviceUrl: getConfig(platform).bobbinUrl,
		fetch: (input, init) => fetch(input, { ...init, credentials: "omit" }),
		// handle normalization would buffer the record before we check its size
		normalizeHandles: false
	});
	const path = await resolveAtPath(ctx, url.pathname);
	if (!path) error(404, "No Tangled page was found for this AT URI.");
	redirect(307, path);
};
