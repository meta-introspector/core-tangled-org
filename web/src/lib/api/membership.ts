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
	type Did
} from "#lib/api/syntax.ts";
import { rkeyFromUri } from "#lib/api/uri.ts";
import type { ControllerInfo } from "#lib/api/tranquil.ts";
import { deleteRecord, putRecord, readRecord } from "#lib/api/write.ts";

export const MEMBER_COLLECTION = nsidOf("org.tangled.org.member");
export const ACCEPTANCE_COLLECTION = nsidOf("org.tangled.org.memberAcceptance");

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

export const getMemberAcceptance = async (
	agent: OAuthUserAgent,
	orgDid: Did
): Promise<Datetime | null> => {
	const record = await readRecord<unknown>(agent, ACCEPTANCE_COLLECTION, recordKeyOf(orgDid));
	if (!record) return null;
	const parsed = v.safeParse(OrgTangledOrgMemberAcceptance.mainSchema, record.value);
	return parsed.ok ? datetimeOf(parsed.value.createdAt) : null;
};

interface MemberRecordEntry {
	memberDid: Did;
	value: OrgTangledOrgMember.Main | null;
}

const didOrNull = (value: string): Did | null => (isDid(value) ? didOf(value) : null);

const listMemberRecords = async (orgAgent: OAuthUserAgent): Promise<MemberRecordEntry[]> => {
	const rpc = createClient(orgAgent);
	const records: MemberRecordEntry[] = [];
	let cursor: string | undefined;
	do {
		const page = await ok(
			rpc.call(listRecordsSchema, {
				params: {
					repo: orgAgent.sub,
					collection: MEMBER_COLLECTION,
					limit: 100,
					...(cursor ? { cursor } : {})
				}
			})
		);
		records.push(
			...page.records.flatMap((record) => {
				const memberDid = didOrNull(rkeyFromUri(record.uri));
				if (!memberDid) return [];
				const parsed = v.safeParse(OrgTangledOrgMember.mainSchema, record.value);
				return [{ memberDid, value: parsed.ok ? parsed.value : null }];
			})
		);
		cursor = page.cursor;
	} while (cursor);
	return records;
};

export const reconcileMemberRecords = async (
	orgAgent: OAuthUserAgent,
	controllers: readonly ControllerInfo[]
): Promise<void> => {
	const active = new Map(
		controllers
			.filter((controller) => controller.isActive)
			.map((controller) => [
				didOf(controller.did),
				membershipRoleOf(controller.grantedScopes)
			])
	);
	const existing = await listMemberRecords(orgAgent);
	await Promise.all([
		...[...active].map(([did, role]) => {
			const record = existing.find((entry) => entry.memberDid === did);
			return record?.value && record.value.role.length === 1 && record.value.role[0] === role
				? Promise.resolve()
				: putMemberRecord(
						orgAgent,
						did,
						role,
						record?.value ? datetimeOf(record.value.createdAt) : undefined
					);
		}),
		...existing
			.filter((entry) => !active.has(entry.memberDid))
			.map((entry) => deleteMemberRecord(orgAgent, entry.memberDid))
	]);
};
