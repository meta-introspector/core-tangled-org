import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { beforeEach, expect, it, vi } from "vitest";
import {
	ACCEPTANCE_COLLECTION,
	canChangeMembershipVisibility,
	deleteAllMemberRecords,
	listMembershipAcceptances,
	MEMBER_COLLECTION,
	membershipRoleOf,
	membershipRoleOfRoles,
	putMemberAcceptance,
	putMemberRecord,
	reconcileMemberRecords
} from "#lib/api/membership.ts";
import { deleteRecord, putRecord } from "#lib/api/write.ts";
import type { ControllerInfo } from "#lib/api/tranquil.ts";
import { resolveMiniDoc } from "#lib/api/identity.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { didOf } from "#lib/api/syntax.ts";
import { loginScope } from "#lib/oauth-client-metadata.ts";

const { call, fetchMock } = vi.hoisted(() => ({ call: vi.fn(), fetchMock: vi.fn() }));

vi.mock("#lib/auth/agent.ts", () => ({ createClient: vi.fn(() => ({ call })) }));
vi.mock("#lib/api/write.ts", () => ({
	deleteRecord: vi.fn(),
	putRecord: vi.fn(),
	readRecord: vi.fn()
}));
vi.mock("#lib/api/identity.ts", () => ({ resolveMiniDoc: vi.fn() }));

const ctx = {} as BobbinContext;
const orgAgent = { sub: "did:plc:org" as Did } as OAuthUserAgent;
const memberAgent = { sub: "did:plc:nel" as Did } as OAuthUserAgent;
const orgDid = didOf("did:plc:org");
const nelDid = didOf("did:plc:nel");

const controller = (did: string, isActive = true): ControllerInfo => ({
	did: didOf(did),
	grantedScopes: "atproto repo:* rpc:*",
	grantedAt: "2025-01-01T00:00:00.000Z",
	isActive,
	isLocal: true
});

const member = (rkey: string, role?: readonly string[]) => ({
	uri: `at://${orgDid}/org.tangled.org.member/${rkey}`,
	value: { $type: "org.tangled.org.member", createdAt: "2025-01-01T00:00:00.000Z", role }
});

const reconcile = (...controllers: ControllerInfo[]) =>
	reconcileMemberRecords(orgAgent, controllers, ctx);

const page = (...records: { uri: string; value: unknown }[]) => ({ ok: true, data: { records } });

beforeEach(() => {
	vi.resetAllMocks();
	vi.stubGlobal("fetch", fetchMock);
	vi.mocked(resolveMiniDoc).mockResolvedValue({ pds: "https://pds.test" } as never);
	fetchMock.mockResolvedValue({ ok: true } as Response);
});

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
it.each([
	[["owner"], "owner"],
	[["member", "viewer"], "member"],
	[["viewer"], "viewer"],
	[["triage"], "viewer"],
	[[], "viewer"]
])("membershipRoleOfRoles(%s) is %s", (roles, role) => {
	expect(membershipRoleOfRoles(roles)).toBe(role);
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

it("drops non-did rkeys and unparseable records when listing acceptances", async () => {
	call.mockResolvedValue(
		page(
			{
				uri: `at://${orgDid}/${ACCEPTANCE_COLLECTION}/${orgDid}`,
				value: {
					$type: "org.tangled.org.memberAcceptance",
					createdAt: "2025-06-01T00:00:00.000Z"
				}
			},
			{ uri: `at://${nelDid}/${ACCEPTANCE_COLLECTION}/3l`, value: {} },
			{
				uri: `at://${nelDid}/${ACCEPTANCE_COLLECTION}/${nelDid}`,
				value: { $type: "org.tangled.org.memberAcceptance" }
			}
		)
	);

	await expect(listMembershipAcceptances(memberAgent)).resolves.toEqual([
		{ did: orgDid, createdAt: "2025-06-01T00:00:00.000Z" }
	]);
});

it("should be somewhat proactive about missing records and inactivate controller accounts, normal about happy ones", async () => {
	call.mockResolvedValue(page(member(nelDid, ["member"]), member("did:plc:teq", ["member"])));
	vi.mocked(putRecord).mockResolvedValue({} as never);
	vi.mocked(deleteRecord).mockResolvedValue();

	await reconcile(
		controller(nelDid),
		controller("did:plc:olaren"),
		controller("did:plc:teq", false)
	);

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
	vi.mocked(putRecord).mockRejectedValueOnce(new Error("probably read-only PDS or smth"));

	await expect(reconcile(controller(nelDid), controller("did:plc:olaren"))).rejects.toThrow(
		"probably read-only PDS or smth"
	);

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

	await reconcile(controller("did:plc:teq", false));

	expect(deleteRecord).toHaveBeenCalledTimes(1);
	expect(deleteRecord).toHaveBeenCalledWith(orgAgent, MEMBER_COLLECTION, "did:plc:teq");
});

it("checks each member's pds for consent, skips unconsented writes, and fails closed", async () => {
	call.mockResolvedValue(page(member(nelDid, ["member"])));
	fetchMock.mockResolvedValue({ ok: false } as Response);
	vi.mocked(resolveMiniDoc).mockRejectedValueOnce(new Error("identity is down"));
	await reconcile(controller("did:plc:teq"), controller(nelDid), controller("did:plc:olaren"));
	expect(String(fetchMock.mock.calls[0][0])).toBe(
		`https://pds.test/xrpc/com.atproto.repo.getRecord?repo=${encodeURIComponent(nelDid)}&collection=${ACCEPTANCE_COLLECTION}&rkey=${encodeURIComponent(orgDid)}`
	);
	expect(putRecord).not.toHaveBeenCalled();
	expect(deleteRecord).not.toHaveBeenCalled();
});

it("attempts every member record delete even when one fails", async () => {
	call.mockResolvedValue(page(member(nelDid, ["member"]), member("did:plc:olaren", ["member"])));
	vi.mocked(deleteRecord).mockRejectedValueOnce(new Error("read-only PDS or smth"));
	await expect(deleteAllMemberRecords(orgAgent)).rejects.toThrow("read-only PDS or smth");
	expect(deleteRecord).toHaveBeenCalledTimes(2);
});
