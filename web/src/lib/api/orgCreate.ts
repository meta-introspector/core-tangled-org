import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "$lib/api/actAs";
import { provisionDelegate, type DelegationService } from "$lib/api/delegation";
import { isValidSubdomain, SUBDOMAIN_MAX_LENGTH, SUBDOMAIN_MIN_LENGTH } from "$lib/subdomain";

// TODO: change this
export const ORG_HANDLE_SUFFIX = ".tranquil.tngl.boltless.dev";

export interface OrgAccount {
	did: Did;
	handle: string;
}

const messageOf = (cause: unknown): string =>
	cause instanceof Error ? cause.message : String(cause);

const validateOrgHandle = (raw: string): string => {
	const handle = raw.trim().toLowerCase();
	if (handle.length < SUBDOMAIN_MIN_LENGTH || handle.length > SUBDOMAIN_MAX_LENGTH) {
		throw new Error(
			`Organization handle must be ${SUBDOMAIN_MIN_LENGTH}-${SUBDOMAIN_MAX_LENGTH} characters.`
		);
	}
	if (!isValidSubdomain(handle)) {
		throw new Error(
			"Organization handle can only contain lowercase letters, digits, and hyphens, and cannot start or end with a hyphen."
		);
	}
	return handle;
};

export const createOrgAccount = async (
	agent: OAuthUserAgent,
	rawHandle: string,
	service: DelegationService
): Promise<OrgAccount> => {
	const handle = validateOrgHandle(rawHandle);
	const fullHandle = `${handle}${ORG_HANDLE_SUFFIX}`;

	const account = await provisionDelegate(agent, fullHandle, service);
	return { did: account.did, handle: account.handle };
};

// the account exists but its first sign-in failed. submitting again would
// spend another quota slot, so the caller gets the org back to navigate to
export class OrgSetupError extends Error {
	readonly org: OrgAccount;

	constructor(org: OrgAccount, cause: unknown) {
		super(`${org.handle} was created, but could not be set up: ${messageOf(cause)}`, { cause });
		this.name = "OrgSetupError";
		this.org = org;
	}
}

export const createOrg = async (
	controllerAgent: OAuthUserAgent,
	rawHandle: string,
	service: DelegationService
): Promise<OrgAccount> => {
	const org = await createOrgAccount(controllerAgent, rawHandle, service);
	try {
		// minting the org's first session also writes its empty profile record
		await getOrCreateDelegatedSession(controllerAgent, org.did);
	} catch (cause) {
		throw new OrgSetupError(org, cause);
	}
	return org;
};
