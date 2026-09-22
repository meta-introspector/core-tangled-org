import type { Did } from "@atcute/lexicons/syntax";
import { deleteStoredSession, type OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "$lib/api/actAs";
import { cached, invalidate } from "$lib/api/cache";
import type { BobbinContext, XrpcRequestInit } from "$lib/api/client";
import { REPO_COUNT } from "$lib/api/descriptors";
import { countOf, enrich, target } from "$lib/api/enrich";
import type { ProfileRecord, RecordList } from "$lib/api/records";
import { listDelegatedAccounts } from "$lib/api/delegation";
import { PROFILE_COLLECTION } from "$lib/api/profile";
import { removeController } from "$lib/api/tranquil";
import { didFromUri } from "$lib/api/uri";
import { forgetOrgDid } from "$lib/auth/accounts";

export type OrganizationRole = "owner" | "member";

export interface UserOrganization {
	did: Did;
	handle: string;
	description?: string;
	repos: number;
	role: OrganizationRole;
	joinedAt: string;
}

const MANAGE_ACCOUNT_SCOPE = "account:*?action=manage";

const controlledKey = (agent: OAuthUserAgent, serviceDid: string) =>
	`controlled:${agent.sub}:${serviceDid}`;

const controlledAccounts = (agent: OAuthUserAgent, serviceDid: string) =>
	cached(controlledKey(agent, serviceDid), 30_000, () =>
		listDelegatedAccounts(agent, serviceDid)
	);

interface OrganizationProfiles {
	profiles: Map<string, ProfileRecord>;
	repos: Map<string, number>;
}

const emptyProfiles: OrganizationProfiles = { profiles: new Map(), repos: new Map() };

const fetchOrganizationProfiles = async (
	ctx: BobbinContext,
	dids: readonly Did[],
	init?: XrpcRequestInit
): Promise<OrganizationProfiles> => {
	const enriched = await enrich<RecordList<ProfileRecord>>(
		ctx,
		{
			xrpc: "sh.tangled.actor.getProfiles",
			params: { actors: dids.map((did) => `at://${did}/${PROFILE_COLLECTION}/self`) },
			enrich: [target(REPO_COUNT, ["items[].uri"])]
		},
		init
	);
	const profiles = new Map<string, ProfileRecord>();
	for (const item of enriched.output.items) {
		profiles.set(didFromUri(item.uri), item.value);
	}
	const repos = new Map(dids.map((did) => [did, countOf(enriched.data, did, REPO_COUNT)]));
	return { profiles, repos };
};

export const listUserOrganizations = async (
	agent: OAuthUserAgent,
	ctx: BobbinContext,
	serviceDid: string,
	init?: XrpcRequestInit
): Promise<UserOrganization[]> => {
	const accounts = await controlledAccounts(agent, serviceDid);
	if (accounts.length === 0) return [];
	const dids = accounts.map((account) => account.did);
	// the profile record carries the description, the appview carries the repo
	// count; neither is essential, so the list still renders if bobbin is down
	const { profiles, repos } = await fetchOrganizationProfiles(ctx, dids, init).catch(
		() => emptyProfiles
	);
	return accounts
		.filter((account) => profiles.get(account.did)?.isOrganization !== false)
		.map((account) => {
			const profile = profiles.get(account.did);
			return {
				did: account.did,
				handle: account.handle ?? account.did,
				description: profile?.description,
				repos: repos.get(account.did) ?? 0,
				role: account.grantedScopes.split(" ").includes(MANAGE_ACCOUNT_SCOPE)
					? "owner"
					: "member",
				joinedAt: account.grantedAt
			};
		});
};

export const viewerControlsOrganization = async (
	agent: OAuthUserAgent,
	serviceDid: string,
	orgDid: string
): Promise<boolean> => {
	const accounts = await controlledAccounts(agent, serviceDid);
	return accounts.some((account) => account.did === orgDid);
};

export const leaveOrganization = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	serviceDid: string
): Promise<void> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	await removeController(orgAgent, controllerAgent.sub as Did);
	invalidate(controlledKey(controllerAgent, serviceDid));
	// the grant is gone, so the org session is dead whether or not the pds
	// accepts the revocation
	await orgAgent.signOut().catch(() => deleteStoredSession(orgDid));
	forgetOrgDid(orgDid);
};
