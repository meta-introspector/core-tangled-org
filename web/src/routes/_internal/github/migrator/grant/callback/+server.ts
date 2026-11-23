import type { RequestHandler } from "./$types";
import { noStore } from "#lib/server/github/index.ts";
import {
	grantError,
	migratorRedirect,
	migratorUnavailable
} from "#lib/server/github/migratorGrant.ts";

const PARAMS = ["code", "state", "iss"] as const;

export const POST: RequestHandler = async (event) => {
	const params = new URLSearchParams();
	for (const name of PARAMS) {
		const value = event.url.searchParams.get(name);
		if (!value) return grantError(400, "InvalidRequest", `${name} is required`);
		params.set(name, value);
	}
	try {
		const location = await migratorRedirect(event, `/oauth/callback?${params}`);
		if (location?.searchParams.get("migrator") !== "granted")
			return grantError(502, "GrantFailed", "the migrator could not complete the grant");
		return new Response(null, { status: 204, headers: noStore() });
	} catch {
		return migratorUnavailable();
	}
};
