import type { Did, Handle } from "@atcute/lexicons/syntax";
import {
	deleteStoredSession,
	whileNoStoredSession,
	type OAuthUserAgent
} from "@atcute/oauth-browser-client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import { cached, invalidate } from "#lib/api/cache.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { listDelegatedAccounts } from "#lib/api/delegation.ts";
import {
	deleteMemberAcceptance,
	deleteMemberRecord,
	hasMemberRecord,
	listMembershipAcceptances
} from "#lib/api/membership.ts";
import { listMemberCollaborations, revokeMemberCollaborations } from "#lib/api/orgMembers.ts";
import { orgPdsSupportsDelegation, orgServiceDid } from "#lib/api/orgPds.ts";
import {
	declineOrganizationInvitation,
	leaveOrganization,
	listUserOrganizations,
	viewerControlsOrganization
} from "#lib/api/organizations.ts";
import { getProfiles } from "#lib/api/records.ts";
import { collect } from "#lib/api/pagination.ts";
import { datetimeOf, didOf, knotOf } from "#lib/api/syntax.ts";
import { removeController } from "#lib/api/tranquil.ts";
import { forgetOrgDid } from "#lib/auth/accounts.ts";

vi.mock("@atcute/oauth-browser-client", () => ({
	deleteStoredSession: vi.fn(),
	whileNoStoredSession: vi.fn()
}));
vi.mock("#lib/api/actAs.ts", () => ({ getOrCreateDelegatedSession: vi.fn() }));
vi.mock("#lib/api/delegation.ts", () => ({ listDelegatedAccounts: vi.fn() }));
vi.mock("#lib/api/membership.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/membership.ts")>()),
	deleteMemberAcceptance: vi.fn(),
	deleteMemberRecord: vi.fn(),
	hasMemberRecord: vi.fn(),
	listMembershipAcceptances: vi.fn()
}));
vi.mock("#lib/api/tranquil.ts", () => ({ removeController: vi.fn() }));
vi.mock("#lib/api/orgMembers.ts", () => ({
	revokeMemberCollaborations: vi.fn(),
	listMemberCollaborations: vi.fn()
}));
vi.mock("#lib/api/orgPds.ts", () => ({
	orgPdsSupportsDelegation: vi.fn(),
	orgServiceDid: vi.fn()
}));
vi.mock("#lib/auth/accounts.ts", () => ({ MAX_ACCOUNTS: 20, forgetOrgDid: vi.fn() }));
vi.mock("#lib/api/pagination.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/pagination.ts")>()),
	collect: vi.fn()
}));
vi.mock("#lib/api/records.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/records.ts")>()),
	getProfiles: vi.fn()
}));
vi.mock("#lib/api/cache.ts", () => ({
	cached: vi.fn((_key: string, _ttl: number, fn: () => Promise<unknown>) => fn()),
	invalidate: vi.fn()
}));

const OWNER_SCOPES =
	"atproto repo:* blob:*/* rpc:* identity:* account:*?action=manage transition:generic";
const EDITOR_SCOPES = "atproto repo:*?action=create blob:*/* rpc:*";

const controllerDid = didOf("did:plc:controller");
const controller = { sub: "did:plc:controller" as Did } as OAuthUserAgent;
const ctx = {} as BobbinContext;
const tranquilDid = didOf("did:web:tranquil.example");
const tangledDid = didOf("did:plc:tangled");
const jolaDid = didOf("did:plc:jola");
const quillDid = didOf("did:plc:quill");

const profileUri = (did: Did) => `at://${did}/org.tangled.actor.profile/self`;

const delegated = (did: Did, handle: Handle, grantedScopes: string, grantedAt: string) => ({
	did,
	handle,
	grantedScopes,
	grantedAt
});

const orgProfile = (did: Did, isOrganization = true) => ({
	uri: profileUri(did),
	value: { $type: "org.tangled.actor.profile", isOrganization }
});

beforeEach(() => {
	vi.resetAllMocks();
	vi.mocked(whileNoStoredSession).mockImplementation(async (_did, run) => {
		run();
		return true;
	});
	vi.mocked(deleteMemberAcceptance).mockResolvedValue();
	vi.mocked(orgPdsSupportsDelegation).mockResolvedValue(true);
	vi.mocked(orgServiceDid).mockResolvedValue(tranquilDid);
	vi.mocked(listMemberCollaborations).mockResolvedValue([]);
	vi.mocked(listMembershipAcceptances).mockResolvedValue([]);
	vi.mocked(hasMemberRecord).mockResolvedValue(false);
	vi.mocked(deleteMemberRecord).mockResolvedValue();
	vi.mocked(revokeMemberCollaborations).mockResolvedValue([]);
	vi.mocked(listDelegatedAccounts).mockResolvedValue([
		delegated(tangledDid, "tangled.org", OWNER_SCOPES, "2025-01-14T09:00:00.000Z"),
		delegated(jolaDid, "jola.tngl.sh", EDITOR_SCOPES, "2025-03-02T09:00:00.000Z"),
		delegated(quillDid, "quill.tngl.sh", "atproto", "2025-04-01T09:00:00.000Z")
	]);
	vi.mocked(getProfiles).mockResolvedValue({
		items: [orgProfile(tangledDid), orgProfile(jolaDid), orgProfile(quillDid)]
	} as never);
});

describe("listUserOrganizations", () => {
	it("lists the controlled accounts with the viewer's role and acceptance", async () => {
		vi.mocked(listMembershipAcceptances).mockResolvedValue([
			{ did: tangledDid, createdAt: datetimeOf("2025-06-01T09:00:00.000Z") }
		]);
		vi.mocked(getOrCreateDelegatedSession).mockImplementation(
			async (_c, did) => ({ sub: did }) as never
		);
		vi.mocked(hasMemberRecord).mockImplementation(async (agent) => agent.sub === jolaDid);
		const organizations = await listUserOrganizations(controller, ctx, tranquilDid);

		expect(getProfiles).toHaveBeenCalledWith(
			ctx,
			[profileUri(tangledDid), profileUri(jolaDid), profileUri(quillDid)],
			undefined
		);
		expect(organizations).toEqual([
			{
				did: tangledDid,
				handle: "tangled.org",
				role: "owner",
				joinedAt: "2025-01-14T09:00:00.000Z",
				acceptedAt: "2025-06-01T09:00:00.000Z",
				pending: false
			},
			{
				did: jolaDid,
				handle: "jola.tngl.sh",
				role: "member",
				joinedAt: "2025-03-02T09:00:00.000Z",
				acceptedAt: null,
				pending: true
			},
			{
				did: quillDid,
				handle: "quill.tngl.sh",
				role: "viewer",
				joinedAt: "2025-04-01T09:00:00.000Z",
				acceptedAt: null,
				pending: false
			}
		]);
	});

	it("skips delegated accounts that aren't organizations", async () => {
		vi.mocked(getProfiles).mockResolvedValue({
			items: [orgProfile(jolaDid, false)]
		} as never);

		const organizations = await listUserOrganizations(controller, ctx, tranquilDid);

		expect(organizations.map((organization) => organization.did)).toEqual([
			tangledDid,
			quillDid
		]);
	});

	it("still lists the organizations when the appview is unreachable", async () => {
		vi.mocked(getProfiles).mockRejectedValue(new Error("bobbin is down"));

		const organizations = await listUserOrganizations(controller, ctx, tranquilDid);

		expect(organizations).toHaveLength(3);
		expect(organizations[0]).toMatchObject({ handle: "tangled.org", role: "owner" });
	});

	// example of a useless test imo. we should really clean these up but I wanna keep it around as a perfect example of testing that grass is green lol
	it("doesn't list/view profiles via API if not controlling any orgs", async () => {
		vi.mocked(listDelegatedAccounts).mockResolvedValue([]);

		await expect(listUserOrganizations(controller, ctx, tranquilDid)).resolves.toEqual([]);
		expect(getProfiles).not.toHaveBeenCalled();
	});

	it("adds accepted orgs that list the viewer and drops stale acceptances", async () => {
		vi.mocked(listDelegatedAccounts).mockResolvedValue([]);
		vi.mocked(listMembershipAcceptances).mockResolvedValue([
			{ did: tangledDid, createdAt: datetimeOf("2025-06-02T09:00:00.000Z") },
			{ did: quillDid, createdAt: datetimeOf("2025-06-03T09:00:00.000Z") }
		]);
		vi.mocked(collect)
			.mockResolvedValueOnce([
				{
					subject: controllerDid,
					createdAt: "2025-06-01T09:00:00.000Z",
					role: ["owner"],
					uri: `at://${controllerDid}/org.tangled.org.member/${controllerDid}`
				}
			] as never)
			.mockResolvedValueOnce([] as never);

		await expect(listUserOrganizations(controller, ctx, tranquilDid)).resolves.toEqual([
			{
				did: tangledDid,
				handle: tangledDid,
				role: "owner",
				joinedAt: "2025-06-01T09:00:00.000Z",
				acceptedAt: "2025-06-02T09:00:00.000Z",
				pending: false
			}
		]);
	});
});

describe("viewerControlsOrganization", () => {
	it("is true only for tranquil-listed orgs and shares one controlled listing with the organizations list", async () => {
		await expect(viewerControlsOrganization(controller, tangledDid)).resolves.toBe(true);
		await expect(
			viewerControlsOrganization(controller, didOf("did:plc:stranger"))
		).resolves.toBe(false);

		await listUserOrganizations(controller, ctx, tranquilDid);

		const keys = vi.mocked(cached).mock.calls.map(([key]) => key);
		const controlled = keys.filter((key) => key.startsWith("controlled:"));
		expect(controlled).toHaveLength(3);
		expect(new Set(controlled).size).toBe(1);
		expect(keys).toContain(`user-organizations:${controllerDid}:${tranquilDid}`);
	});

	it("surfaces a failed listing instead of denying quietly", async () => {
		vi.mocked(listDelegatedAccounts).mockRejectedValue(new Error("tranquil is down"));

		await expect(viewerControlsOrganization(controller, tangledDid)).rejects.toThrow(
			"tranquil is down"
		);
	});
});

describe("leaveOrganization", () => {
	const leave = () => leaveOrganization(controller, ctx, tangledDid, "tangled.org", tranquilDid);

	it("deletes the membership records, revokes the viewer's grant, and forgets the organization", async () => {
		const signOut = vi.fn().mockResolvedValue(undefined);
		vi.mocked(getOrCreateDelegatedSession).mockResolvedValue({
			signOut
		} as unknown as OAuthUserAgent);
		vi.mocked(removeController).mockResolvedValue({ success: true });

		vi.mocked(deleteMemberRecord).mockRejectedValue(new Error("RecordNotFound"));
		vi.mocked(deleteMemberAcceptance).mockRejectedValue(new Error("RecordNotFound"));

		await expect(leave()).resolves.toEqual({ stillOn: [], delegating: true });

		expect(getOrCreateDelegatedSession).toHaveBeenCalledWith(controller, tangledDid);
		expect(deleteMemberRecord).toHaveBeenCalledWith(expect.anything(), controllerDid);
		expect(deleteMemberAcceptance).toHaveBeenCalledWith(controller, tangledDid);
		expect(vi.mocked(deleteMemberRecord).mock.invocationCallOrder[0]).toBeLessThan(
			vi.mocked(removeController).mock.invocationCallOrder[0]
		);
		expect(removeController).toHaveBeenCalledWith(expect.anything(), controllerDid);
		expect(signOut).toHaveBeenCalledWith({ onlyThisSession: true });
		expect(forgetOrgDid).toHaveBeenCalledWith(tangledDid);
		await listUserOrganizations(controller, ctx, tranquilDid);
		expect(invalidate).toHaveBeenCalledWith(vi.mocked(cached).mock.calls[0][0]);
	});

	it.each([false, true])(
		"keeps the organization marked when another session survives (replaced: %s)",
		async (replaced) => {
			let stored = replaced;
			vi.mocked(deleteStoredSession).mockImplementationOnce(() => {
				stored = false;
			});
			vi.mocked(whileNoStoredSession).mockImplementationOnce(async (_did, run) => {
				if (stored) return false;
				run();
				return true;
			});
			const signOut = vi.fn().mockRejectedValue(new TypeError("fetch failed"));
			vi.mocked(getOrCreateDelegatedSession).mockResolvedValue({
				signOut
			} as unknown as OAuthUserAgent);
			vi.mocked(removeController).mockResolvedValue({ success: true });

			await leave();

			expect(stored).toBe(replaced);
			expect(forgetOrgDid).toHaveBeenCalledTimes(replaced ? 0 : 1);
		}
	);

	it("surfaces a failed org session instead of a clean leave", async () => {
		vi.mocked(getOrCreateDelegatedSession).mockRejectedValue(new Error("no grant"));

		await expect(leave()).rejects.toThrow("no grant");

		expect(deleteMemberAcceptance).toHaveBeenCalledWith(controller, tangledDid);
		expect(deleteMemberRecord).not.toHaveBeenCalled();
		expect(removeController).not.toHaveBeenCalled();
		expect(forgetOrgDid).not.toHaveBeenCalled();
	});

	it("keeps the organization when the grant cannot be revoked", async () => {
		vi.mocked(getOrCreateDelegatedSession).mockResolvedValue({
			signOut: vi.fn()
		} as unknown as OAuthUserAgent);
		vi.mocked(removeController).mockRejectedValue(new Error("Forbidden"));

		await expect(leave()).rejects.toThrow("Forbidden");
		expect(forgetOrgDid).not.toHaveBeenCalled();
		expect(invalidate).not.toHaveBeenCalled();
	});

	it("leaves a self-hosted org through the acceptance alone", async () => {
		vi.mocked(orgPdsSupportsDelegation).mockResolvedValue(false);
		const leftover = {
			repoDid: didOf("did:plc:reef"),
			name: "reef",
			knot: knotOf("knot.test")
		};
		vi.mocked(listMemberCollaborations).mockResolvedValue([leftover]);

		const { stillOn, delegating } = await leave();

		expect(stillOn).toEqual([leftover]);
		expect(delegating).toBe(false);
		expect(listMemberCollaborations).toHaveBeenCalledWith(
			ctx,
			tangledDid,
			"tangled.org",
			controllerDid
		);
		expect(revokeMemberCollaborations).not.toHaveBeenCalled();
		expect(getOrCreateDelegatedSession).not.toHaveBeenCalled();
		expect(deleteMemberRecord).not.toHaveBeenCalled();
		expect(removeController).not.toHaveBeenCalled();
		expect(forgetOrgDid).not.toHaveBeenCalled();
	});

	it("reports a failed grant listing instead of a clean leave", async () => {
		vi.mocked(orgPdsSupportsDelegation).mockResolvedValue(false);
		vi.mocked(listMemberCollaborations).mockRejectedValue(new Error("index is down"));

		await expect(leave()).rejects.toThrow("index is down");

		expect(deleteMemberAcceptance).toHaveBeenCalledWith(controller, tangledDid);
		expect(getOrCreateDelegatedSession).not.toHaveBeenCalled();
		expect(deleteMemberRecord).not.toHaveBeenCalled();
	});
});

it("declineOrganizationInvitation revokes only the grant on a delegating pds and forgets otherwise", async () => {
	vi.mocked(getOrCreateDelegatedSession).mockResolvedValue({ signOut: async () => {} } as never);
	await declineOrganizationInvitation(controller, jolaDid);
	expect(removeController).toHaveBeenCalledWith(expect.anything(), controllerDid);
	expect(deleteMemberAcceptance).not.toHaveBeenCalled();
	expect(deleteMemberRecord).not.toHaveBeenCalled();
	expect(forgetOrgDid).toHaveBeenCalledWith(jolaDid);

	vi.clearAllMocks();
	vi.mocked(orgPdsSupportsDelegation).mockResolvedValue(false);
	await declineOrganizationInvitation(controller, jolaDid);
	expect(removeController).not.toHaveBeenCalled();
	expect(forgetOrgDid).toHaveBeenCalledWith(jolaDid);
});
