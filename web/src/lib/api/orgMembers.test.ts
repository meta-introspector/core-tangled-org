import type { Did, Handle } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { deleteMemberRecord, listMemberRecords, putMemberRecord } from "#lib/api/membership.ts";
import {
	inviteOrganizationMembers,
	listOrganizationMembers,
	removeOrganizationMember,
	revokeMemberCollaborations
} from "#lib/api/orgMembers.ts";
import { collect } from "#lib/api/pagination.ts";
import { getRepoByRepoDid } from "#lib/api/records.ts";
import { addCollaborator, removeCollaborator } from "#lib/api/repoSettings.ts";
import { didOf, knotOf } from "#lib/api/syntax.ts";
import {
	addController,
	getScopePresets,
	listControllers,
	removeController,
	type ControllerInfo
} from "#lib/api/tranquil.ts";

vi.mock("#lib/api/actAs.ts", () => ({ getOrCreateDelegatedSession: vi.fn() }));
vi.mock("#lib/api/membership.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/membership.ts")>()),
	deleteMemberRecord: vi.fn(),
	putMemberRecord: vi.fn(),
	listMemberRecords: vi.fn()
}));
vi.mock("#lib/api/pagination.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/pagination.ts")>()),
	collect: vi.fn()
}));
vi.mock("#lib/api/records.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/records.ts")>()),
	getRepoByRepoDid: vi.fn()
}));
vi.mock("#lib/api/repoSettings.ts", () => ({
	addCollaborator: vi.fn(),
	removeCollaborator: vi.fn()
}));
vi.mock("#lib/api/tranquil.ts", () => ({
	addController: vi.fn(),
	getScopePresets: vi.fn(),
	listControllers: vi.fn(),
	removeController: vi.fn()
}));

const OWNER_SCOPES =
	"atproto repo:* blob:*/* rpc:* identity:* account:*?action=manage transition:generic";
const EDITOR_SCOPES = "atproto repo:*?action=create repo:*?action=update blob:*/* rpc:*";

const controller = { sub: "did:plc:controller" as Did } as OAuthUserAgent;
const orgAgent = { sub: "did:plc:org" as Did } as OAuthUserAgent;
const orgDid = didOf("did:plc:org");
const baileyDid = didOf("did:plc:bailey");
const olarenDid = didOf("did:plc:olaren");
const nelDid = didOf("did:plc:nel");
const ctx = {} as BobbinContext;

const aController = (
	did: Did,
	handle: Handle | undefined,
	grantedScopes: string,
	grantedAt: string,
	isActive = true
): ControllerInfo => ({ did, handle, grantedScopes, grantedAt, isActive, isLocal: true });

beforeEach(() => {
	vi.resetAllMocks();
	vi.mocked(getOrCreateDelegatedSession).mockResolvedValue(orgAgent);
	vi.mocked(getScopePresets).mockResolvedValue([
		{ name: "owner", label: "Owner", description: "", scopes: OWNER_SCOPES },
		{ name: "editor", label: "Editor", description: "", scopes: EDITOR_SCOPES }
	]);
	vi.mocked(deleteMemberRecord).mockResolvedValue();
	vi.mocked(listMemberRecords).mockResolvedValue([]);
	vi.mocked(putMemberRecord).mockResolvedValue({} as never);
});

describe("listOrganizationMembers", () => {
	it("lists the active controllers of the organization with their roles", async () => {
		vi.mocked(listControllers).mockResolvedValue([
			aController(baileyDid, "bailey.test", OWNER_SCOPES, "2025-01-14T09:00:00.000Z"),
			aController(olarenDid, undefined, EDITOR_SCOPES, "2025-03-02T09:00:00.000Z"),
			aController("did:plc:gone", undefined, EDITOR_SCOPES, "2025-03-03T09:00:00.000Z", false)
		]);
		vi.mocked(listMemberRecords).mockResolvedValue([
			{ memberDid: baileyDid, value: null },
			{ memberDid: didOf("did:plc:gone"), value: null }
		]);

		const members = await listOrganizationMembers(controller, orgDid);

		expect(getOrCreateDelegatedSession).toHaveBeenCalledWith(controller, orgDid);
		expect(listControllers).toHaveBeenCalledWith(orgAgent);
		expect(members.members).toEqual([
			{
				did: baileyDid,
				handle: "bailey.test",
				role: "owner",
				grantedAt: "2025-01-14T09:00:00.000Z"
			},
			{
				did: olarenDid,
				handle: undefined,
				role: "member",
				grantedAt: "2025-03-02T09:00:00.000Z"
			}
		]);
		expect(members.published).toBe(true);
		expect(deleteMemberRecord).toHaveBeenCalledWith(orgAgent, didOf("did:plc:gone"));
		expect(deleteMemberRecord).toHaveBeenCalledTimes(1);
	});

	it("still lists members when the records can't be read", async () => {
		vi.mocked(listControllers).mockResolvedValue([
			aController(nelDid, undefined, OWNER_SCOPES, "2025-03-03T09:00:00.000Z")
		]);
		vi.mocked(listMemberRecords).mockRejectedValue(new Error("read-only PDS"));

		const members = await listOrganizationMembers(controller, orgDid);

		expect(members.members).toHaveLength(1);
		expect(members.published).toBeUndefined();
	});
});

describe("inviteOrganizationMembers", () => {
	it("ought to add every invitee as controller and create a member PDS record for each", async () => {
		vi.mocked(listMemberRecords).mockResolvedValue([{ memberDid: orgDid, value: null }]);

		await inviteOrganizationMembers(controller, orgDid, [baileyDid, olarenDid]);

		expect(getScopePresets).toHaveBeenCalledWith(orgAgent);
		expect(vi.mocked(addController).mock.calls).toEqual([
			[orgAgent, { controllerDid: baileyDid, grantedScopes: EDITOR_SCOPES }],
			[orgAgent, { controllerDid: olarenDid, grantedScopes: EDITOR_SCOPES }]
		]);
		expect(vi.mocked(putMemberRecord).mock.calls).toEqual([
			[orgAgent, baileyDid, "member"],
			[orgAgent, olarenDid, "member"]
		]);
	});

	it("skips member records when the organization is private", async () => {
		await inviteOrganizationMembers(controller, orgDid, [baileyDid]);
		expect(addController).toHaveBeenCalledTimes(1);
		expect(putMemberRecord).not.toHaveBeenCalled();
	});

	it("should still add collaborators when PDS member record can't be written", async () => {
		vi.mocked(listMemberRecords).mockResolvedValue([{ memberDid: orgDid, value: null }]);
		vi.mocked(putMemberRecord).mockRejectedValue(new Error("InsufficientScope"));
		const repo = { repoDid: didOf("did:plc:repo"), name: "repo", knot: knotOf("knot.test") };

		const failed = await inviteOrganizationMembers(controller, orgDid, [nelDid], [repo]);

		expect(failed).toEqual([]);
		expect(addCollaborator).toHaveBeenCalledWith(orgAgent, "knot.test", repo.repoDid, nelDid);
	});

	it("shouldn't do anything if you don't have editor role on PDS", async () => {
		vi.mocked(getScopePresets).mockResolvedValue([]);

		await expect(inviteOrganizationMembers(controller, orgDid, [baileyDid])).rejects.toThrow(
			/editor role/
		);
		expect(addController).not.toHaveBeenCalled();
		expect(putMemberRecord).not.toHaveBeenCalled();
	});
});

describe("removeOrganizationMember", () => {
	it("removes the grant and record, revoking collaborations and reporting failures only when asked", async () => {
		await expect(
			removeOrganizationMember(controller, ctx, orgDid, "org.test", olarenDid, false)
		).resolves.toEqual({ failedCollaborations: [], recordDeleted: true });
		expect(removeController).toHaveBeenCalledWith(orgAgent, olarenDid);
		expect(deleteMemberRecord).toHaveBeenCalledWith(orgAgent, olarenDid);
		expect(collect).not.toHaveBeenCalled();

		const reefDid = didOf("did:plc:reef");
		vi.mocked(collect)
			.mockResolvedValueOnce([{ uri: `at://${reefDid}/x/y` }] as never)
			.mockResolvedValueOnce([{ subject: nelDid }] as never);
		vi.mocked(getRepoByRepoDid).mockResolvedValue({
			knot: "knot.test",
			value: { declaration: { name: "reef" } }
		} as never);
		vi.mocked(deleteMemberRecord).mockRejectedValue(new Error("pds is down"));
		vi.mocked(removeCollaborator).mockRejectedValue(new Error("knot is down"));

		await expect(
			removeOrganizationMember(controller, ctx, orgDid, "org.test", nelDid, true)
		).resolves.toEqual({
			failedCollaborations: [{ repoDid: reefDid, name: "reef", knot: "knot.test" }],
			recordDeleted: false
		});
		expect(removeCollaborator).toHaveBeenCalledWith(orgAgent, "knot.test", reefDid, nelDid);
	});
});

describe("revokeMemberCollaborations", () => {
	it("throws when the collaboration listing fails instead of reading it as empty", async () => {
		vi.mocked(collect).mockRejectedValue(new Error("index is down"));

		await expect(
			revokeMemberCollaborations(orgAgent, ctx, orgDid, "org.test", nelDid)
		).rejects.toThrow("Couldn't check your collaborator repositories on org.test.");
		expect(removeCollaborator).not.toHaveBeenCalled();
	});
});
