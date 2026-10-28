import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import { provisionDelegate, type DelegationService } from "#lib/api/delegation.ts";
import { ensureProfile, PROFILE_COLLECTION } from "#lib/api/profile.ts";
import type { ProfileRecord } from "#lib/api/records.ts";
import { isValidSubdomain, SUBDOMAIN_MAX_LENGTH, SUBDOMAIN_MIN_LENGTH } from "#lib/subdomain.ts";

export const ORG_PROFILE_MARKER: ProfileRecord = {
	$type: PROFILE_COLLECTION,
	isOrganization: true
};

export interface OrgAccount {
	did: Did;
	handle: string;
}

export interface CreatedOrg extends OrgAccount {
	warnings: string[];
}

const validateOrgHandle = (raw: string, handleDomain: string | undefined): string => {
	if (!handleDomain) throw new Error("Organization creation is not configured.");
	const label = raw.trim().toLowerCase();
	if (label.length < SUBDOMAIN_MIN_LENGTH || label.length > SUBDOMAIN_MAX_LENGTH) {
		throw new Error(
			`Organization name must be ${SUBDOMAIN_MIN_LENGTH}-${SUBDOMAIN_MAX_LENGTH} characters.`
		);
	}
	if (!isValidSubdomain(label)) {
		throw new Error(
			"Organization name can only contain lowercase letters, digits, and hyphens, and cannot start or end with a hyphen."
		);
	}
	return `${label}.${handleDomain}`;
};

export const createOrgAccount = async (
	agent: OAuthUserAgent,
	rawHandle: string,
	service: DelegationService
): Promise<OrgAccount> => {
	const handle = validateOrgHandle(rawHandle, service.handleDomain);

	const account = await provisionDelegate(agent, handle, service);
	return { did: account.did, handle: account.handle };
};

const messageOf = (cause: unknown): string =>
	cause instanceof Error ? cause.message : String(cause);

export const createOrg = async (
	controllerAgent: OAuthUserAgent,
	rawHandle: string,
	service: DelegationService,
	existingOrg?: OrgAccount
): Promise<CreatedOrg> => {
	const org = existingOrg ?? (await createOrgAccount(controllerAgent, rawHandle, service));
	let step = "organization session";
	try {
		const orgAgent = await getOrCreateDelegatedSession(controllerAgent, org.did).catch(() =>
			getOrCreateDelegatedSession(controllerAgent, org.did)
		);
		step = "profile write";
		await ensureProfile(orgAgent, ORG_PROFILE_MARKER);
	} catch (cause) {
		console.error(`organization setup failed at ${step}`, org.did, cause);
		return {
			...org,
			warnings: [
				`Unable to set up the organization's profile: ${step} failed (${messageOf(cause)}). Try again later.`
			]
		};
	}
	return { ...org, warnings: [] };
};
