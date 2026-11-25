import { isHandle, type ActorIdentifier, type Did as RawDid } from "@atcute/lexicons/syntax";
import { whileNoStoredSession, type OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import { cached, invalidate } from "#lib/api/cache.ts";
import type { BobbinContext, XrpcRequestInit } from "#lib/api/client.ts";
import { listDelegatedAccounts } from "#lib/api/delegation.ts";
import { PROFILE_COLLECTION } from "#lib/api/profile.ts";
import { getProfiles, type ProfileRecord } from "#lib/api/records.ts";
import { removeController } from "#lib/api/tranquil.ts";
import { didFromUri } from "#lib/api/uri.ts";
import {
	deleteMemberAcceptance,
	deleteMemberRecord,
	getMemberAcceptance,
	membershipRoleOf,
	type MembershipRole
} from "#lib/api/membership.ts";
import { datetimeOf, didOf, type Datetime, type Did } from "#lib/api/syntax.ts";
import { forgetOrgDid } from "#lib/auth/accounts.ts";

export interface UserOrganization {
	did: Did;
	handle: ActorIdentifier;
	role: MembershipRole;
	joinedAt: Datetime;
	acceptedAt: Datetime | null;
}

const controlledKey = (agent: OAuthUserAgent, serviceDid: string) =>
	`controlled:${agent.sub}:${serviceDid}`;

const controlledAccounts = (agent: OAuthUserAgent, serviceDid: string) =>
	cached(controlledKey(agent, serviceDid), 30_000, () =>
		listDelegatedAccounts(agent, serviceDid)
	);

const fetchOrganizationProfiles = async (
	ctx: BobbinContext,
	dids: readonly Did[],
	init?: XrpcRequestInit
): Promise<Map<string, ProfileRecord>> => {
	const list = await getProfiles(
		ctx,
		dids.map((did) => `at://${did}/${PROFILE_COLLECTION}/self`),
		init
	);
	return new Map(list.items.map((item) => [didFromUri(item.uri), item.value]));
};

export const listUserOrganizations = async (
	agent: OAuthUserAgent,
	ctx: BobbinContext,
	serviceDid: string,
	init?: XrpcRequestInit
): Promise<UserOrganization[]> => {
	const grants = (await controlledAccounts(agent, serviceDid)).map((account) => ({
		did: didOf(account.did),
		account
	}));
	if (grants.length === 0) return [];
	const profiles = await fetchOrganizationProfiles(
		ctx,
		grants.map(({ did }) => did),
		init
	).catch(() => new Map<string, ProfileRecord>());
	const organizations = grants.filter(({ did }) => profiles.get(did)?.isOrganization !== false);
	return Promise.all(
		organizations.map(async ({ did, account }) => ({
			did,
			handle: isHandle(account.handle) ? account.handle : did,
			role: membershipRoleOf(account.grantedScopes),
			joinedAt: datetimeOf(account.grantedAt),
			acceptedAt: await getMemberAcceptance(agent, did).catch(() => null)
		}))
	);
};

export const viewerControlsOrganization = async (
	agent: OAuthUserAgent,
	serviceDid: string,
	orgDid: string
): Promise<boolean> => {
	const accounts = await controlledAccounts(agent, serviceDid);
	return accounts.some((account) => account.did === orgDid);
};

export const viewerOwnsOrganization = async (
	agent: OAuthUserAgent,
	serviceDid: string,
	orgDid: string
): Promise<boolean> => {
	const accounts = await controlledAccounts(agent, serviceDid);
	return accounts.some(
		(account) => account.did === orgDid && membershipRoleOf(account.grantedScopes) === "owner"
	);
};

export const leaveOrganization = async (
	controllerAgent: OAuthUserAgent,
	orgDid: RawDid,
	serviceDid: string
): Promise<void> => {
	await deleteMemberAcceptance(controllerAgent, didOf(orgDid)).catch(() => undefined);
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	await deleteMemberRecord(orgAgent, didOf(controllerAgent.sub)).catch(() => undefined);
	await removeController(orgAgent, controllerAgent.sub);
	invalidate(controlledKey(controllerAgent, serviceDid));
	await orgAgent.signOut({ onlyThisSession: true }).catch(() => {});
	await whileNoStoredSession(orgDid, () => forgetOrgDid(orgDid));
};
