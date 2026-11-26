import { ok } from "@atcute/client";
import { mainSchema as listRecordsSchema } from "@atcute/atproto/types/repo/listRecords";
import { isDid } from "@atcute/lexicons/syntax";
import * as v from "@atcute/lexicons/validations";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createClient } from "#lib/auth/agent.ts";
import { missingPermissions, type Permission } from "#lib/auth/scopes.ts";
import * as OrgTangledOrgMember from "#lib/api/lexicons/types/org/tangled/org/member.ts";
import * as OrgTangledOrgMemberAcceptance from "#lib/api/lexicons/types/org/tangled/org/memberAcceptance.ts";
import {
	datetimeOf,
	didOf,
	nsidOf,
	recordKeyOf,
	type Datetime,
	type Did,
	type Nsid
} from "#lib/api/syntax.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import type { ControllerInfo } from "#lib/api/tranquil.ts";
import { deleteRecord, putRecord, readRecord } from "#lib/api/write.ts";
import { paginateBy } from "#lib/api/pagination.ts";
import { buildUrl } from "#lib/api/_request.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";

export const MEMBER_COLLECTION = nsidOf("org.tangled.org.member");
export const ACCEPTANCE_COLLECTION = nsidOf("org.tangled.org.memberAcceptance");
const GET_RECORD = nsidOf("com.atproto.repo.getRecord");

export type MembershipRole = "owner" | "member" | "viewer";

export const MEMBERSHIP_ROLE_LABELS: Readonly<Record<MembershipRole, string>> = {
	owner: "Owner",
	member: "Member",
	viewer: "Viewer"
};

const ACCOUNT_SCOPE = /^account:(?<attr>[^?]*)(?:\?(?<query>.*))?$/;

const coversManageAccount = (token: string): boolean => {
	const groups = ACCOUNT_SCOPE.exec(token)?.groups;
	if (groups?.attr !== "*") return false;
	return new URLSearchParams(groups.query ?? "").getAll("action").includes("manage");
};

export const membershipRoleOf = (grantedScopes: string): MembershipRole => {
	const tokens = grantedScopes.split(/\s+/);
	if (tokens.some(coversManageAccount)) return "owner";
	return tokens.includes("rpc:*") ? "member" : "viewer";
};
export const membershipRoleOfRoles = (roles: readonly string[]): MembershipRole =>
	roles.includes("owner") ? "owner" : roles.includes("member") ? "member" : "viewer";

const ACCEPTANCE_PERMISSION: Permission = {
	resource: "repo",
	collection: ACCEPTANCE_COLLECTION,
	actions: ["create", "update", "delete"]
};

export const canChangeMembershipVisibility = (agent: OAuthUserAgent): boolean =>
	missingPermissions(agent.session.token.scope, [ACCEPTANCE_PERMISSION]).length === 0;

export const putMemberRecord = (
	orgAgent: OAuthUserAgent,
	memberDid: Did,
	role: MembershipRole,
	createdAt: Datetime = datetimeOf(new Date().toISOString())
): Promise<unknown> =>
	putRecord(orgAgent, MEMBER_COLLECTION, recordKeyOf(memberDid), {
		$type: "org.tangled.org.member",
		createdAt,
		role: [role]
	} satisfies OrgTangledOrgMember.Main);

export const deleteMemberRecord = (orgAgent: OAuthUserAgent, memberDid: Did): Promise<void> =>
	deleteRecord(orgAgent, MEMBER_COLLECTION, recordKeyOf(memberDid));

export const putMemberAcceptance = (agent: OAuthUserAgent, orgDid: Did): Promise<unknown> =>
	putRecord(agent, ACCEPTANCE_COLLECTION, recordKeyOf(orgDid), {
		$type: "org.tangled.org.memberAcceptance",
		createdAt: datetimeOf(new Date().toISOString())
	} satisfies OrgTangledOrgMemberAcceptance.Main);

export const deleteMemberAcceptance = (agent: OAuthUserAgent, orgDid: Did): Promise<void> =>
	deleteRecord(agent, ACCEPTANCE_COLLECTION, recordKeyOf(orgDid));

export const hasMemberRecord = async (orgAgent: OAuthUserAgent, memberDid: Did): Promise<boolean> =>
	(await readRecord<OrgTangledOrgMember.Main>(
		orgAgent,
		MEMBER_COLLECTION,
		recordKeyOf(memberDid)
	)) !== null;

const didOrNull = (value: string): Did | null => (isDid(value) ? didOf(value) : null);

const listCollectionRecords = (agent: OAuthUserAgent, collection: Nsid) => {
	const rpc = createClient(agent);
	return Array.fromAsync(
		paginateBy(async (cursor) => {
			const page = await ok(
				rpc.call(listRecordsSchema, {
					params: {
						repo: agent.sub,
						collection,
						limit: 100,
						...(cursor ? { cursor } : {})
					}
				})
			);
			return { items: page.records, cursor: page.cursor };
		})
	);
};

export const listMembershipAcceptances = async (
	agent: OAuthUserAgent
): Promise<{ did: Did; createdAt: Datetime }[]> =>
	(await listCollectionRecords(agent, ACCEPTANCE_COLLECTION)).flatMap((record) => {
		const did = didOrNull(rkeyFromUri(record.uri));
		if (!did) return [];
		const parsed = v.safeParse(OrgTangledOrgMemberAcceptance.mainSchema, record.value);
		return parsed.ok ? [{ did, createdAt: datetimeOf(parsed.value.createdAt) }] : [];
	});

interface MemberRecordEntry {
	memberDid: Did;
	value: OrgTangledOrgMember.Main | null;
}

export const listMemberRecords = (orgAgent: OAuthUserAgent): Promise<MemberRecordEntry[]> =>
	listCollectionRecords(orgAgent, MEMBER_COLLECTION).then((records) =>
		records.flatMap((record) => {
			const memberDid = didOrNull(rkeyFromUri(record.uri));
			if (!memberDid) return [];
			const parsed = v.safeParse(OrgTangledOrgMember.mainSchema, record.value);
			return [{ memberDid, value: parsed.ok ? parsed.value : null }];
		})
	);

const acceptedMembership = async (
	ctx: BobbinContext,
	memberDid: Did,
	orgDid: Did
): Promise<boolean> => {
	const { pds } = await resolveMiniDoc(ctx, memberDid);
	const response = await fetch(
		buildUrl(pds, GET_RECORD, {
			repo: memberDid,
			collection: ACCEPTANCE_COLLECTION,
			rkey: recordKeyOf(orgDid)
		})
	);
	return response.ok;
};

const raiseFirstFailure = (results: PromiseSettledResult<unknown>[]): void => {
	const failure = results.find((result) => result.status === "rejected");
	if (failure?.status === "rejected") throw failure.reason;
};

export const reconcileMemberRecords = async (
	orgAgent: OAuthUserAgent,
	controllers: readonly ControllerInfo[],
	ctx: BobbinContext
): Promise<void> => {
	const active = new Map(
		controllers
			.filter((controller) => controller.isActive)
			.map((controller) => [
				didOf(controller.did),
				membershipRoleOf(controller.grantedScopes)
			])
	);
	const members = [...active.keys()];
	const org = didOf(orgAgent.sub);
	const consents = await Promise.all(
		members.map((did) => acceptedMembership(ctx, did, org).catch(() => false))
	);
	const consented = new Set(members.filter((_, index) => consents[index]));
	const existing = await listMemberRecords(orgAgent);
	const puts = [...active].flatMap(([did, role]) => {
		if (!consented.has(did)) return [];
		const record = existing.find((entry) => entry.memberDid === did);
		return [
			record?.value && record.value.role.length === 1 && record.value.role[0] === role
				? Promise.resolve()
				: putMemberRecord(
						orgAgent,
						did,
						role,
						record?.value ? datetimeOf(record.value.createdAt) : undefined
					)
		];
	});
	const deletes = existing
		.filter((entry) => !active.has(entry.memberDid))
		.map((entry) => deleteMemberRecord(orgAgent, entry.memberDid));
	raiseFirstFailure(await Promise.allSettled([...puts, ...deletes]));
};

export const deleteAllMemberRecords = async (orgAgent: OAuthUserAgent): Promise<void> => {
	const records = await listMemberRecords(orgAgent);
	raiseFirstFailure(
		await Promise.allSettled(
			records.map((record) => deleteMemberRecord(orgAgent, record.memberDid))
		)
	);
};
