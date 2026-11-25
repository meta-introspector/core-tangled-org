import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { beforeEach, expect, it, vi } from "vitest";
import {
	ACCEPTANCE_COLLECTION,
	canChangeMembershipVisibility,
	getMemberAcceptance,
	MEMBER_COLLECTION,
	membershipRoleOf,
	putMemberAcceptance,
	putMemberRecord,
	reconcileMemberRecords
} from "#lib/api/membership.ts";
import { deleteRecord, putRecord, readRecord } from "#lib/api/write.ts";
import type { ControllerInfo } from "#lib/api/tranquil.ts";
import { didOf } from "#lib/api/syntax.ts";
import { loginScope } from "#lib/oauth-client-metadata.ts";

const { call } = vi.hoisted(() => ({ call: vi.fn() }));

vi.mock("#lib/auth/agent.ts", () => ({ createClient: vi.fn(() => ({ call })) }));
vi.mock("#lib/api/write.ts", () => ({
	deleteRecord: vi.fn(),
	putRecord: vi.fn(),
	readRecord: vi.fn()
}));

const orgAgent = { sub: "did:plc:org" as Did } as OAuthUserAgent;
const memberAgent = { sub: "did:plc:nel" as Did } as OAuthUserAgent;
const orgDid = didOf("did:plc:org");
const nelDid = didOf("did:plc:nel");

const controller = (did: string, grantedScopes: string, isActive = true): ControllerInfo => ({
	did: didOf(did),
	grantedScopes,
	grantedAt: "2025-01-01T00:00:00.000Z",
	isActive,
	isLocal: true
});

const member = (rkey: string, role?: readonly string[]) => ({
	uri: `at://${orgDid}/org.tangled.org.member/${rkey}`,
	value: { $type: "org.tangled.org.member", createdAt: "2025-01-01T00:00:00.000Z", role }
});

const page = (...records: { uri: string; value: unknown }[]) => ({ ok: true, data: { records } });

const acceptance = (createdAt?: string) => ({
	value: { $type: "org.tangled.org.memberAcceptance", createdAt },
	written: null
});

beforeEach(() => vi.resetAllMocks());

it.each([
	["atproto repo:* account:*?action=manage", "owner"],
	["atproto repo:* account:*?action=read&action=manage", "owner"],
	["atproto repo:* rpc:*", "member"],
	["atproto repo:*", "viewer"],
	["atproto account:*", "viewer"],
	["atproto repo:* rpc:farm.tranquil.delegation.listControlledAccounts?aud=*", "viewer"]
])("membershipRoleOf(%s) is %s", (grantedScopes, role) => {
	expect(membershipRoleOf(grantedScopes)).toBe(role);
});

it("should make sure that someone's older session that was created before the concept of org acceptance record, be prompted to sign in again", () => {
	const agentOf = (scope: string) => ({ session: { token: { scope } } }) as OAuthUserAgent;
	const stale = loginScope.replace("repo:org.tangled.org.memberAcceptance ", "");

	expect(canChangeMembershipVisibility(agentOf(loginScope))).toBe(true);
	expect(canChangeMembershipVisibility(agentOf(stale))).toBe(false);
});

it("should put in member and acceptance records", async () => {
	await putMemberRecord(orgAgent, nelDid, "member");
	await putMemberAcceptance(memberAgent, orgDid);

	expect(putRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, nelDid, {
		$type: "org.tangled.org.member",
		createdAt: expect.any(String),
		role: ["member"]
	});
	expect(putRecord).toHaveBeenCalledWith(memberAgent, ACCEPTANCE_COLLECTION, orgDid, {
		$type: "org.tangled.org.memberAcceptance",
		createdAt: expect.any(String)
	});
});

it("should vaguely care about acceptance date", async () => {
	vi.mocked(readRecord)
		.mockResolvedValueOnce(acceptance("2025-06-01T00:00:00.000Z"))
		.mockResolvedValueOnce(acceptance())
		.mockResolvedValueOnce(null);

	await expect(getMemberAcceptance(memberAgent, orgDid)).resolves.toBe(
		"2025-06-01T00:00:00.000Z"
	);
	await expect(getMemberAcceptance(memberAgent, orgDid)).resolves.toBeNull();
	await expect(getMemberAcceptance(memberAgent, orgDid)).resolves.toBeNull();
});

it("should be somewhat proactive about missing records and inactivate controller accounts, normal about happy ones", async () => {
	call.mockResolvedValue(page(member(nelDid, ["member"]), member("did:plc:teq", ["member"])));
	vi.mocked(putRecord).mockResolvedValue({} as never);
	vi.mocked(deleteRecord).mockResolvedValue();

	await reconcileMemberRecords(orgAgent, [
		controller(nelDid, "atproto repo:* rpc:*"),
		controller("did:plc:olaren", "atproto repo:* rpc:*"),
		controller("did:plc:teq", "atproto repo:* rpc:*", false)
	]);

	expect(putRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, "did:plc:olaren", {
		$type: "org.tangled.org.member",
		createdAt: expect.any(String),
		role: ["member"]
	});
	expect(putRecord).toHaveBeenCalledTimes(1);
	expect(deleteRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, "did:plc:teq");
	expect(deleteRecord).toHaveBeenCalledTimes(1);
});

it("should actively garden drifted/unparseable records, also dead accounts", async () => {
	call.mockResolvedValue(
		page(member(nelDid, ["viewer"]), member("did:plc:olaren"), member("did:plc:erin"))
	);
	vi.mocked(putRecord).mockResolvedValue({} as never);

	await reconcileMemberRecords(orgAgent, [
		controller(nelDid, "atproto repo:* rpc:*"),
		controller("did:plc:olaren", "atproto repo:* rpc:*")
	]);

	expect(putRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, nelDid, {
		$type: "org.tangled.org.member",
		createdAt: "2025-01-01T00:00:00.000Z",
		role: ["member"]
	});
	expect(putRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, "did:plc:olaren", {
		$type: "org.tangled.org.member",
		createdAt: expect.any(String),
		role: ["member"]
	});
	expect(putRecord).toHaveBeenCalledTimes(2);
	expect(deleteRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, "did:plc:erin");
	expect(deleteRecord).toHaveBeenCalledTimes(1);
});

// right?? unless we wanna garden these out too. but if I'm testing something on purpose and tangled nukes what it thinks are bad records on my behalf i wouldn't be very happy.
it("shouldn't mess with wonky records in case someone is doing something with them on purpose", async () => {
	call.mockResolvedValue(page(member("self", ["member"]), member("did:plc:teq", ["member"])));

	await reconcileMemberRecords(orgAgent, [
		controller("did:plc:teq", "atproto repo:* rpc:*", false)
	]);

	expect(deleteRecord).toHaveBeenCalledTimes(1);
	expect(deleteRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, "did:plc:teq");
});
