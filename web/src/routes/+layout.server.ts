import { createBobbinClient } from "$lib/api/client";
import { migrationPending } from "$lib/migration/status";
import { getPublicConfig } from "$lib/server/config";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = async ({ cookies, fetch, platform }) => {
	const did = cookies.get("tangled.currentDid");
	const handle = cookies.get("tangled.currentHandle");
	const publicConfig = getPublicConfig(platform);

	// fail open, oauth writes go to the real pds either way
	const pending = did
		? await migrationPending(
				createBobbinClient({ serviceUrl: publicConfig.bobbinUrl, fetch }),
				did,
				publicConfig
			).catch(() => false)
		: false;

	return {
		publicConfig,
		auth: did ? { did, handle: handle ?? did } : null,
		migrationPending: pending
	};
};
