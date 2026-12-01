import { createBobbinClient } from "#lib/api/client.ts";
import { NUDGE_COOKIE } from "#lib/auth/onboarding.ts";
import { cookieDiffFold } from "#lib/components/repo/diffFold.ts";
import { cookieDiffStyle } from "#lib/components/repo/diffStyle.ts";
import { cookieTimelineFollowing } from "#lib/components/timeline/timelineFollowing.ts";
import { migrationPending } from "#lib/migration/status.ts";
import { currentAccount } from "#lib/server/account.ts";
import { viewerPreviews } from "#lib/server/featurePreviews.ts";
import { getPublicConfig } from "#lib/server/config.ts";
import { viewerClaims, viewerCookie } from "#lib/server/viewer.ts";
import type { LayoutServerLoad } from "./$types";

export const load: LayoutServerLoad = async (event) => {
	const { cookies, fetch, platform, url, request } = event;
	const auth = currentAccount(event);
	const did = auth?.did;
	const viewer = viewerClaims(cookies.get(viewerCookie({ url, request })));
	const featurePreviews = viewerPreviews(viewer, did);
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
		featurePreviews,
		viewer,
		migrationPending: pending,
		onboardingNudge: did !== undefined && cookies.get(NUDGE_COOKIE) === did,
		diffStyle: cookieDiffStyle(cookies),
		diffFold: cookieDiffFold(cookies),
		timelineFollowing: cookieTimelineFollowing(cookies)
	};
};
