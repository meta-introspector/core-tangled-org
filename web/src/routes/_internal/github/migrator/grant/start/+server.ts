import { json } from "@sveltejs/kit";
import { isDid } from "@atcute/lexicons/syntax";
import type { RequestHandler } from "./$types";
import { noStore } from "#lib/server/github/index.ts";
import {
	grantError,
	migratorRedirect,
	migratorUnavailable
} from "#lib/server/github/migratorGrant.ts";

export const POST: RequestHandler = async (event) => {
	const did = event.url.searchParams.get("did");
	if (!did || !isDid(did)) return grantError(400, "InvalidRequest", "a valid did is required");
	try {
		const location = await migratorRedirect(
			event,
			`/oauth/start?did=${encodeURIComponent(did)}`
		);
		if (!location)
			return grantError(502, "UpstreamFailure", "the migrator could not start the grant");
		return json({ url: location.href }, { headers: noStore() });
	} catch {
		return migratorUnavailable();
	}
};
