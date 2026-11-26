import GitFork from "$icon/git-fork";
import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { AUTH_KEY } from "#lib/auth.svelte.ts";
import RepoCreationForm from "#lib/components/repo/RepoCreationForm.svelte";

vi.mock("$app/state", () => ({ page: { data: {} } }));
vi.mock("#lib/api/delegation.ts", () => ({
	listDelegatedAccounts: async () => [
		{ did: "did:plc:org", handle: "org.test", grantedAt: "2026-01-01T00:00:00Z" }
	]
}));
vi.mock("#lib/api/orgMembers.ts", () => ({
	addCollaborators: vi.fn(),
	listOrganizationMembers: async () => [
		{ did: "did:plc:bob", handle: "bob.test", role: "member" }
	]
}));

const user = { did: "did:plc:alice", handle: "alice.test", addedAt: 0 };
let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
});

const openForm = (privateForkKnot?: string) => {
	const auth = {
		currentUser: user,
		accounts: [user],
		agentFor: async () => ({ sub: user.did }),
		hasAccount: () => false,
		bobbinUrl: "https://bobbin.test"
	};
	component = mount(RepoCreationForm, {
		target: document.body,
		context: new Map([[AUTH_KEY, auth]]),
		props: {
			initial: { name: "project", description: "" },
			icon: GitFork,
			canBePrivate: true,
			privateForkKnot,
			delegationDid: "did:web:delegation.test",
			ownerHandle: "org.test",
			submit: vi.fn(),
			submitLabel: "Save repository",
			pendingLabel: "Saving repository…"
		}
	});
};

it("leaves organization members unchecked when forking a private repository", async () => {
	openForm("source-knot.test");
	const member = page.getByRole("checkbox", { name: "Select bob.test" });
	await expect.element(member).not.toBeChecked();
	await member.click();
	await expect.element(member).toBeChecked();
});

it("still preselects organization members for ordinary private repository creation", async () => {
	openForm();
	await page.getByRole("radio", { name: "Private" }).click();
	await expect.element(page.getByRole("checkbox", { name: "Select bob.test" })).toBeChecked();
});
