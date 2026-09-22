import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "$lib/api/actAs";
import type { BobbinContext } from "$lib/api/client";
import { writeProfile } from "$lib/api/profileSettings";
import type { ProfileRecord } from "$lib/api/records";

export const saveOrganizationProfile = async (
	ctx: BobbinContext,
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	record: ProfileRecord
): Promise<ProfileRecord> => {
	const written: ProfileRecord = { ...record, isOrganization: true };
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	return writeProfile(ctx, orgAgent, written);
};
