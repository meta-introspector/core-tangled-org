import { PRIVATE_REPOS } from "#lib/featurePreviews.ts";
import GitFork from "$icon/git-fork";
import { mount, unmount, type ComponentProps } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { page as appPage } from "$app/state";
import { editSavedServices } from "#lib/api/preferences.ts";
import { PRIVATE_REPOS_CAPABILITY } from "#lib/api/knot.ts";
import { AUTH_KEY } from "#lib/auth.svelte.ts";
import RepoCreationForm from "#lib/components/repo/RepoCreationForm.svelte";
import { NO_PRIVATE_KNOTS } from "#lib/components/repo/ServicePicker.svelte";
import NewRepo from "#routes/repo/new/+page.svelte";

vi.mock("$app/state", () => ({
	page: {
		data: {
			publicConfig: {
				primaryKnotHostname: "knot.test",
				primarySpindleHostname: "spindle.test"
			}
		},
		url: new URL("https://tangled.test/repo/new")
	}
}));
vi.mock("#lib/api/actAs.ts", () => ({
	getOrCreateDelegatedSession: async () => ({ sub: "did:plc:org" })
}));
vi.mock("#lib/api/delegation.ts", () => ({
	listDelegatedAccounts: async () => [
		{ did: "did:plc:org", handle: "org.test", grantedAt: "2026-01-01T00:00:00Z" }
	]
}));
vi.mock("#lib/api/preferences.ts", async (original) => ({
	...(await original<typeof import("#lib/api/preferences.ts")>()),
	getPreferences: async () => savedKnots,
	editSavedServices: vi.fn(async () => {})
}));
vi.mock("#lib/api/orgMembers.ts", () => ({
	addCollaborators: vi.fn(),
	listOrganizationMembers: async () => [
		{ did: "did:plc:bob", handle: "bob.test", role: "member" }
	]
}));

const user = { did: "did:plc:alice", handle: "alice.test", addedAt: 0 };
let savedKnots = { knots: [] as string[], spindles: [], privateKnots: [] };
const privateKnots = new Set([
	"source-knot.test",
	"target-knot.test",
	"able.test",
	"other-able.test"
]);
const pageData = (data: object) => ((appPage as { data: object }).data = data);
let component: ReturnType<typeof mount> | undefined;
beforeEach(() => {
	const realFetch = globalThis.fetch;
	vi.stubGlobal(
		"fetch",
		vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
			const probed = String(input).match(/\/_internal\/knot\/(.+)$/)?.[1];
			if (probed === undefined) return realFetch(input, init);
			return Response.json({
				capabilities: privateKnots.has(probed) ? [PRIVATE_REPOS_CAPABILITY] : ["knot-acl"]
			});
		})
	);
});
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	savedKnots = { knots: [], spindles: [], privateKnots: [] };
	pageData({});
	vi.unstubAllGlobals();
	vi.mocked(editSavedServices).mockClear();
});

const auth = {
	currentUser: user,
	accounts: [user],
	agentFor: async () => ({ sub: user.did }),
	hasAccount: () => false,
	bobbinUrl: "https://bobbin.test"
};

const openForm = (privateSourceKnot?: string, ownerHandle = "org.test") => {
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
			ownerHandle,
			submit,
			submitLabel: "Save repository",
			pendingLabel: "Saving repository…"
		}
	});
	return submit;
};

it("submits the hosted spindle by default with Advanced closed", async () => {
	const submit = openForm();
	await page.getByRole("button", { name: "Save repository" }).click();
	await expect
		.poll(() => submit)
		.toHaveBeenCalledWith(
			expect.objectContaining({ spindle: "spindle.test" }),
			expect.anything()
		);
});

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

it.each([false, true])("shows private creation only with the preview (%s)", async (enabled) => {
	const data = {
		publicConfig: { bobbinUrl: auth.bobbinUrl },
		featurePreviews: enabled ? [PRIVATE_REPOS] : []
	} as unknown as ComponentProps<typeof NewRepo>["data"];
	component = mount(NewRepo, {
		target: document.body,
		context: new Map([[AUTH_KEY, auth]]),
		props: { data }
	});
	const privateOption = page.getByRole("radio", { name: "Private" });
	if (enabled) await expect.element(privateOption).toBeVisible();
	else {
		await expect.element(privateOption).not.toBeInTheDocument();
		await expect.element(page.getByText(/unless you make it private/)).not.toBeInTheDocument();
	}
});

const knotRadio = (host: string) => page.getByRole("radio", { name: host, exact: true });

it("offers only knots that can host a private repo once it's private, and all of them again when public", async () => {
	pageData({ publicConfig: { primaryKnotHostname: "knot1.test" } });
	savedKnots = { ...savedKnots, knots: ["old.test", "able.test", "other-able.test"] };
	openForm(undefined, "alice.test");
	await expect.element(page.getByRole("radio", { name: /Hosted by Tangled/ })).toBeChecked();

	await page.getByRole("radio", { name: "Private" }).click();
	await expect.element(knotRadio("able.test")).toBeChecked();
	await expect.element(knotRadio("other-able.test")).toBeVisible();
	await expect.element(knotRadio("old.test")).not.toBeInTheDocument();
	await expect
		.element(page.getByRole("radio", { name: /Hosted by Tangled/ }))
		.not.toBeInTheDocument();

	await page.getByRole("radio", { name: "Public" }).click();
	await expect.element(knotRadio("old.test")).toBeVisible();
	await expect.element(page.getByRole("radio", { name: /Hosted by Tangled/ })).toBeVisible();
});

it("says so when none of the knots can host a private repo, and selects none", async () => {
	pageData({ publicConfig: { primaryKnotHostname: "knot1.test" } });
	savedKnots = { ...savedKnots, knots: ["old.test"] };
	openForm(undefined, "alice.test");
	await page.getByRole("radio", { name: "Private" }).click();
	await expect.element(page.getByText(NO_PRIVATE_KNOTS)).toBeVisible();
	await expect.element(knotRadio("old.test")).not.toBeInTheDocument();
	await expect.element(page.getByRole("button", { name: "Save repository" })).toBeDisabled();
});

it("refuses a private repo on a typed knot that can't host it, before saving anything", async () => {
	const submit = openForm(undefined, "alice.test");
	await page.getByRole("radio", { name: "Private" }).click();
	await page.getByRole("textbox", { name: "Knot address" }).fill("old.test");
	await page.getByRole("button", { name: "Save repository" }).click();
	await expect.element(page.getByRole("alert")).toBeVisible();
	expect(submit).not.toHaveBeenCalled();
	expect(editSavedServices).not.toHaveBeenCalled();
});

it("drops the upstream knot from a private fork's choices when it can't host the fork", async () => {
	savedKnots = { ...savedKnots, knots: ["able.test"] };
	openForm("old.test", "alice.test");
	await expect.element(knotRadio("able.test")).toBeChecked();
	await expect.element(knotRadio("old.test")).not.toBeInTheDocument();
});
