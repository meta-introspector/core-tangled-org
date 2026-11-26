import GitFork from "$icon/git-fork";
import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { AUTH_KEY } from "#lib/auth.svelte.ts";
import RepoCreationForm from "#lib/components/repo/RepoCreationForm.svelte";

vi.mock("$app/state", () => ({ page: { data: {} } }));
vi.mock("#lib/api/actAs.ts", () => ({
	getOrCreateDelegatedSession: async () => ({ sub: "did:plc:org" })
}));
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

const openForm = (privateSourceKnot?: string) => {
	const auth = {
		currentUser: user,
		accounts: [user],
		agentFor: async () => ({ sub: user.did }),
		hasAccount: () => false,
		bobbinUrl: "https://bobbin.test"
	};
	const submit = vi.fn().mockRejectedValue(new Error("stop after submit"));
	component = mount(RepoCreationForm, {
		target: document.body,
		context: new Map([[AUTH_KEY, auth]]),
		props: {
			initial: { name: "project", description: "" },
			icon: GitFork,
			canBePrivate: true,
			privateSourceKnot,
			delegationDid: "did:web:delegation.test",
			ownerHandle: "org.test",
			submit,
			submitLabel: "Save repository",
			pendingLabel: "Saving repository…"
		}
	});
	return submit;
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

it("defaults to the upstream knot but allows retrying a private fork on another knot", async () => {
	const submit = openForm("source-knot.test");
	await expect.element(page.getByRole("radio", { name: "source-knot.test" })).toBeChecked();
	const retry = page.getByRole("button", { name: "Retry import" });
	await expect.element(retry).not.toBeInTheDocument();

	await page.getByRole("textbox", { name: "Knot address" }).fill("target-knot.test");
	await page.getByRole("checkbox", { name: "Remember this knot" }).click();
	await expect.element(page.getByRole("radio", { name: "Public" })).not.toBeInTheDocument();
	await page.getByRole("button", { name: "Save repository" }).click();
	await expect
		.poll(() => submit)
		.toHaveBeenCalledWith(
			expect.objectContaining({ knot: "target-knot.test", private: true }),
			expect.objectContaining({ retryImport: false })
		);
	await retry.click();
	await expect
		.poll(() => submit)
		.toHaveBeenLastCalledWith(
			expect.objectContaining({ knot: "target-knot.test", private: true }),
			expect.objectContaining({
				retryImport: true,
				controller: expect.objectContaining({ did: user.did })
			})
		);
});
