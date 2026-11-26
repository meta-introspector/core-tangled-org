import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import { canChangeHandle } from "#lib/api/handle.ts";
import { PROFILE_COLLECTION, putProfile } from "#lib/api/profile.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { saveAvatar } from "#lib/api/profileSettings.ts";
import type { ProfileRecord } from "#lib/api/records.ts";

export const saveOrganizationProfile = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	record: ProfileRecord
): Promise<ProfileRecord> => {
	const written: ProfileRecord = { ...record };
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	await putProfile(orgAgent, written);
	return written;
};

// an organization session made before its owner allowed handle changes keeps the old scope
export const organizationHandleAgent = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did
): Promise<OAuthUserAgent> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	if (canChangeHandle(orgAgent) || !canChangeHandle(controllerAgent)) return orgAgent;
	await orgAgent.signOut({ onlyThisSession: true }).catch(() => {});
	return getOrCreateDelegatedSession(controllerAgent, orgDid);
};

export const saveOrganizationAvatar = async (
	ctx: BobbinContext,
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	image: Blob | null,
	current: ProfileRecord | null
): Promise<ProfileRecord> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	return saveAvatar(ctx, orgAgent, image, {
		$type: PROFILE_COLLECTION,
		...current,
		isOrganization: true
	});
};
