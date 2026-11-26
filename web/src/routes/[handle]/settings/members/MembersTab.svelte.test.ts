import { page } from "vitest/browser";
import { afterEach, describe, expect, it, vi } from "vitest";
import { mount, unmount } from "svelte";
import type { Did, Handle } from "@atcute/lexicons/syntax";
import type * as Membership from "#lib/api/membership.ts";
import MembersTab from "./MembersTab.svelte";

const { getAuth, listOrganizationMembers, removeOrganizationMember } = vi.hoisted(() => ({
	getAuth: vi.fn(),
	listOrganizationMembers: vi.fn(),
	removeOrganizationMember: vi.fn()
}));

vi.mock("#lib/auth.svelte.ts", () => ({ getAuth }));
vi.mock("#lib/api/orgMembers.ts", () => ({ listOrganizationMembers, removeOrganizationMember }));
vi.mock("#lib/api/orgPds.ts", () => ({ orgPdsSupportsDelegation: async () => true }));
vi.mock("#lib/api/membership.ts", async (original) => ({
	...(await original<typeof Membership>()),
	deleteAllMemberRecords: vi.fn(),
	reconcileMemberRecords: vi.fn()
}));
vi.mock("#lib/api/organizations.ts", () => ({
	leaveOrganization: vi.fn(),
	leftoverCollaboratorMessage: () => ""
}));
vi.mock("$app/navigation", () => ({ goto: vi.fn(), refreshAll: vi.fn(), beforeNavigate: vi.fn() }));
vi.mock("$app/paths", () => ({ resolve: (path: string) => path }));
vi.mock("$app/state", () => ({ page: { state: {}, data: {} } }));
vi.mock("$app/env", () => ({ browser: true }));

const org = "did:plc:dock";
const owner = "did:plc:squid";
const member = "did:plc:nel";
const grantedAt = "2026-01-01T00:00:00.000Z";

let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	vi.resetAllMocks();
});

const open = () => {
	getAuth.mockReturnValue({
		agent: { sub: owner },
		currentDid: owner,
		bobbinUrl: "https://bobbin.test"
	});
	listOrganizationMembers.mockResolvedValue({
		members: [
			{ did: owner, handle: "squid.test", role: "owner", grantedAt },
			{ did: member, handle: "nel.test", role: "member", grantedAt }
		],
		controllers: [],
		published: false
	});
	removeOrganizationMember.mockResolvedValue({ failedCollaborations: [], recordDeleted: true });
	component = mount(MembersTab, {
		target: document.body,
		props: { handle: "dock.test" as Handle, did: org as Did }
	});
};

describe("removing a member", () => {
	it.each([
		["revokes their collaborator access by default", false, true],
		["keeps it when the box is ticked", true, false]
	])("%s", async (_, keep, revoke) => {
		open();
		await page.getByRole("button", { name: "More actions for nel.test" }).click();
		await page.getByRole("menuitem", { name: "Remove" }).click();
		if (keep) {
			await page
				.getByRole("checkbox", {
					name: "Retain collaborator access on the org's repositories"
				})
				.click();
		}
		await page.getByRole("button", { name: "Remove member" }).click();
		await expect
			.poll(() => vi.mocked(removeOrganizationMember).mock.calls)
			.toEqual([[expect.anything(), expect.anything(), org, "dock.test", member, revoke]]);
	});
});
