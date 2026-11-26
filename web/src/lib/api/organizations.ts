import { isHandle, type ActorIdentifier, type Did as RawDid } from "@atcute/lexicons/syntax";
import { whileNoStoredSession, type OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import { cached, invalidate } from "#lib/api/cache.ts";
import type { BobbinContext, XrpcRequestInit } from "#lib/api/client.ts";
import { listDelegatedAccounts } from "#lib/api/delegation.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";
import { collect, type PageItem } from "#lib/api/pagination.ts";
import { PROFILE_COLLECTION } from "#lib/api/profile.ts";
import { getProfiles, type ProfileRecord } from "#lib/api/records.ts";
import { removeController } from "#lib/api/tranquil.ts";
import { didFromUri } from "#lib/api/uri.ts";
import {
	deleteMemberAcceptance,
	deleteMemberRecord,
	hasMemberRecord,
	listMembershipAcceptances,
	membershipRoleOf,
	membershipRoleOfRoles,
	type MembershipRole
} from "#lib/api/membership.ts";
import {
	listMemberCollaborations,
	revokeMemberCollaborations,
	type MemberCollaboration
} from "#lib/api/orgMembers.ts";
import { orgPdsSupportsDelegation, orgServiceDid } from "#lib/api/orgPds.ts";
import { datetimeOf, didOf, type Datetime, type Did } from "#lib/api/syntax.ts";
import { MAX_ACCOUNTS, forgetOrgDid } from "#lib/auth/accounts.ts";

export interface UserOrganization {
	did: Did;
	handle: ActorIdentifier;
	role: MembershipRole;
	joinedAt: Datetime;
	acceptedAt: Datetime | null;
	/** org has already written a member record that points at us, and/but we haven't countersigned it */
	pending: boolean;
}

const controlledKey = (agent: OAuthUserAgent, serviceDid: Did) =>
	`controlled:${agent.sub}:${serviceDid}`;

const controlledAccounts = (agent: OAuthUserAgent, serviceDid: Did) =>
	cached(controlledKey(agent, serviceDid), 30_000, () =>
		listDelegatedAccounts(agent, serviceDid)
	);

const fetchOrganizationProfiles = async (
	ctx: BobbinContext,
	dids: readonly Did[],
	init?: XrpcRequestInit
): Promise<Map<Did, ProfileRecord>> => {
	const list = await getProfiles(
		ctx,
		dids.map((did) => `at://${did}/${PROFILE_COLLECTION}/self`),
		init
	);
	return new Map(list.items.map((item) => [didFromUri(item.uri), item.value]));
};

export const listPublicMembers = async (
	ctx: BobbinContext,
	orgDid: Did,
	init?: XrpcRequestInit
): Promise<PageItem<"org.tangled.org.listMembers">[]> =>
	collect(
		ctx,
		"org.tangled.org.listMembers",
		{ subject: orgDid, limit: 100 },
		{ ...init, max: 1000 }
	);

// See how there's not like, a literal invitation, it's just the public PDS record.
const invitedTo = async (agent: OAuthUserAgent, orgDid: Did): Promise<boolean> => {
	try {
		const orgAgent = await getOrCreateDelegatedSession(agent, orgDid);
		return await hasMemberRecord(orgAgent, didOf(agent.sub));
	} catch {
		return false;
	}
};

// organizations the user controls on the app's tranquil, plus ones they
// accepted elsewhere, where the org's public member list proves the org's side
const fetchUserOrganizations = async (
	agent: OAuthUserAgent,
	ctx: BobbinContext,
	serviceDid: Did,
	init?: XrpcRequestInit
): Promise<UserOrganization[]> => {
	const grants = (await controlledAccounts(agent, serviceDid)).map((account) => ({
		did: didOf(account.did),
		account
	}));
	const controlled = new Set(grants.map(({ did }) => did));
	const acceptances = await listMembershipAcceptances(agent).catch(() => []);
	const beyond = acceptances.filter(({ did }) => !controlled.has(did)).slice(0, MAX_ACCOUNTS);
	const found = await Promise.all(
		beyond.map(async ({ did, createdAt }): Promise<UserOrganization | null> => {
			const members = await listPublicMembers(ctx, did, init).catch(() => []);
			const row = members.find((item) => item.subject === agent.sub);
			if (!row) return null;
			const handle = await resolveMiniDoc(ctx, did, init)
				.then((doc) => doc.handle)
				.catch(() => undefined);
			return {
				did,
				handle: handle && isHandle(handle) ? handle : did,
				role: membershipRoleOfRoles(row.role),
				joinedAt: datetimeOf(row.createdAt),
				acceptedAt: createdAt,
				pending: false
			};
		})
	);
	const discovered = found.filter((entry) => entry !== null);
	if (grants.length === 0) return discovered;
	const profiles = await fetchOrganizationProfiles(
		ctx,
		grants.map(({ did }) => did),
		init
	).catch(() => new Map<Did, ProfileRecord>());
	const organizations = grants.filter(({ did }) => profiles.get(did)?.isOrganization !== false);
	const controlledEntries = await Promise.all(
		organizations.map(async ({ did, account }): Promise<UserOrganization> => {
			const acceptedAt =
				acceptances.find((acceptance) => acceptance.did === did)?.createdAt ?? null;
			return {
				did,
				handle: isHandle(account.handle) ? account.handle : did,
				role: membershipRoleOf(account.grantedScopes),
				joinedAt: datetimeOf(account.grantedAt),
				acceptedAt,
				pending: acceptedAt === null && (await invitedTo(agent, did))
			};
		})
	);
	return [...controlledEntries, ...discovered];
};

const userOrganizationsKey = (agent: OAuthUserAgent, serviceDid: Did) =>
	`user-organizations:${agent.sub}:${serviceDid}`;

export const invalidateUserOrganizations = (agent: OAuthUserAgent, serviceDid: Did): void =>
	invalidate(userOrganizationsKey(agent, serviceDid));

export const listUserOrganizations = (
	agent: OAuthUserAgent,
	ctx: BobbinContext,
	serviceDid: Did,
	init?: XrpcRequestInit
): Promise<UserOrganization[]> =>
	cached(userOrganizationsKey(agent, serviceDid), 30_000, () =>
		fetchUserOrganizations(agent, ctx, serviceDid, init)
	);

const controlledAccount = async (agent: OAuthUserAgent, orgDid: Did) => {
	const serviceDid = await orgServiceDid(orgDid);
	if (!serviceDid) return null;
	return (
		(await controlledAccounts(agent, serviceDid)).find(
			(account) => account.did === orgDid
		) ?? null
	);
};

export const viewerControlsOrganization = async (
	agent: OAuthUserAgent,
	orgDid: Did
): Promise<boolean> => (await controlledAccount(agent, orgDid)) !== null;

export const viewerOwnsOrganization = async (
	agent: OAuthUserAgent,
	orgDid: Did
): Promise<boolean> => {
	const account = await controlledAccount(agent, orgDid);
	return account !== null && membershipRoleOf(account.grantedScopes) === "owner";
};

interface LeftOrganization {
	stillOn: MemberCollaboration[];
	delegating: boolean;
}

export const leaveOrganization = async (
	controllerAgent: OAuthUserAgent,
	ctx: BobbinContext,
	orgDid: RawDid,
	orgHandle: ActorIdentifier,
	serviceDid: Did | undefined
): Promise<LeftOrganization> => {
	const org = didOf(orgDid);
	const self = didOf(controllerAgent.sub);
	try {
		await deleteMemberAcceptance(controllerAgent, org);
	} catch {}
	const delegating = await orgPdsSupportsDelegation(org);
	if (!delegating) {
		const stillOn = await listMemberCollaborations(ctx, org, orgHandle, self);
		if (serviceDid) invalidate(userOrganizationsKey(controllerAgent, serviceDid));
		return { stillOn, delegating: false };
	}
	const orgService = await orgServiceDid(org);
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	const stillOn = await revokeMemberCollaborations(orgAgent, ctx, org, orgHandle, self);
	await deleteMemberRecord(orgAgent, self).catch(() => undefined);
	await removeController(orgAgent, controllerAgent.sub);
	if (orgService) invalidate(controlledKey(controllerAgent, orgService));
	if (serviceDid) {
		invalidate(controlledKey(controllerAgent, serviceDid));
		invalidate(userOrganizationsKey(controllerAgent, serviceDid));
	}
	await orgAgent.signOut({ onlyThisSession: true }).catch(() => {});
	await whileNoStoredSession(orgDid, () => forgetOrgDid(orgDid));
	return { stillOn, delegating: true };
};

export const declineOrganizationInvitation = async (
	controllerAgent: OAuthUserAgent,
	orgDid: RawDid
): Promise<void> => {
	const org = didOf(orgDid);
	if (!(await orgPdsSupportsDelegation(org).catch(() => false))) {
		forgetOrgDid(org);
		return;
	}
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	await removeController(orgAgent, controllerAgent.sub);
	const orgService = await orgServiceDid(org).catch(() => null);
	if (orgService) {
		invalidate(controlledKey(controllerAgent, orgService));
		invalidate(userOrganizationsKey(controllerAgent, orgService));
	}
	await orgAgent.signOut({ onlyThisSession: true }).catch(() => {});
	await whileNoStoredSession(orgDid, () => forgetOrgDid(orgDid));
};

export const leftoverCollaboratorMessage = (
	orgHandle: ActorIdentifier,
	repos: readonly MemberCollaboration[]
): string =>
	`You left ${orgHandle}, but you are still a collaborator on ${repos
		.map((repo) => repo.name)
		.join(", ")}. An owner of the org has to remove you from the access settings of each repository. Just be a good citizen, okay? We're all in this together.`;
