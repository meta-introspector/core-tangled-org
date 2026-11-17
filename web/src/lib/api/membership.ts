import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import type * as OrgTangledGraphMember from "#lib/api/lexicons/types/org/tangled/graph/member.ts";
import type * as OrgTangledGraphMembership from "#lib/api/lexicons/types/org/tangled/graph/membership.ts";
import { nsidOf, recordKeyOf } from "#lib/api/syntax.ts";
import { deleteRecord, putRecord, readRecord } from "#lib/api/write.ts";

export const MEMBER_COLLECTION = nsidOf("org.tangled.graph.member");
export const MEMBERSHIP_COLLECTION = nsidOf("org.tangled.graph.membership");

export const grantMembership = async (orgAgent: OAuthUserAgent, memberDid: Did): Promise<void> => {
	await putRecord<OrgTangledGraphMember.Main>(
		orgAgent,
		MEMBER_COLLECTION,
		recordKeyOf(memberDid),
		{ $type: "org.tangled.graph.member", createdAt: new Date().toISOString() }
	);
};

export const revokeMembership = (orgAgent: OAuthUserAgent, memberDid: Did): Promise<void> =>
	deleteRecord(orgAgent, MEMBER_COLLECTION, recordKeyOf(memberDid));

export const showMembership = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	orgAgent?: OAuthUserAgent
): Promise<void> => {
	await grantMembership(
		orgAgent ?? (await getOrCreateDelegatedSession(controllerAgent, orgDid)),
		controllerAgent.sub
	);
	await putRecord<OrgTangledGraphMembership.Main>(
		controllerAgent,
		MEMBERSHIP_COLLECTION,
		recordKeyOf(orgDid),
		{ $type: "org.tangled.graph.membership", createdAt: new Date().toISOString() }
	);
};

export const hideMembership = (agent: OAuthUserAgent, orgDid: Did): Promise<void> =>
	deleteRecord(agent, MEMBERSHIP_COLLECTION, recordKeyOf(orgDid));

export const isMembershipShown = async (agent: OAuthUserAgent, orgDid: Did): Promise<boolean> =>
	(await readRecord<OrgTangledGraphMembership.Main>(
		agent,
		MEMBERSHIP_COLLECTION,
		recordKeyOf(orgDid)
	)) !== null;
