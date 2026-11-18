import { createBobbinClient } from "#lib/api/client.ts";
import { NUDGE_COOKIE } from "#lib/auth/onboarding.ts";
import { cookieDiffFold } from "#lib/components/repo/diffFold.ts";
import { cookieDiffStyle } from "#lib/components/repo/diffStyle.ts";
import { migrationPending } from "#lib/migration/status.ts";
import { currentAccount } from "#lib/server/account.ts";
import { getPublicConfig } from "#lib/server/config.ts";
import { viewerClaims, viewerCookie } from "#lib/server/viewer.ts";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = async ({ cookies, fetch, platform, url, request }) => {
	const auth = currentAccount({ cookies, url, request });
	const did = auth?.did;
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
		auth,
		viewer: viewerClaims(cookies.get(viewerCookie({ url, request }))),
		migrationPending: pending,
		onboardingNudge: did !== undefined && cookies.get(NUDGE_COOKIE) === did,
		diffStyle: cookieDiffStyle(cookies),
		diffFold: cookieDiffFold(cookies)
	};
};
