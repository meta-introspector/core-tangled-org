import { mount, unmount } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { AUTH_KEY } from "#lib/auth.svelte.ts";
import { PRIVATE_REPOS_CAPABILITY } from "#lib/api/knot.ts";
import UrlRepoImporter, { URL_IMPORT_DRAFT } from "#lib/components/import/UrlRepoImporter.svelte";
import { NO_PRIVATE_KNOTS } from "#lib/components/repo/ServicePicker.svelte";

vi.mock("$app/state", () => ({
	page: { data: {}, url: new URL("https://tangled.test/repo/migrate") }
}));

let component: ReturnType<typeof mount> | undefined;
beforeEach(() => {
	const realFetch = globalThis.fetch;
	vi.stubGlobal(
		"fetch",
		vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
			const probed = String(input).match(/\/_internal\/knot\/(.+)$/)?.[1];
			if (probed === undefined) return realFetch(input, init);
			return Response.json({
				capabilities: probed === "able.test" ? [PRIVATE_REPOS_CAPABILITY] : ["knot-acl"]
			});
		})
	);
});
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	sessionStorage.removeItem(URL_IMPORT_DRAFT);
	vi.unstubAllGlobals();
});

const openImport = (canBePrivate: boolean, knots = ["knot.test"]) => {
	component = mount(UrlRepoImporter, {
		target: document.body,
		context: new Map([[AUTH_KEY, {}]]),
		props: { knots, migratorUrl: "https://migrator.test", canBePrivate }
	});
};

const restorePrivateDraft = (knotChoice: string) =>
	sessionStorage.setItem(
		URL_IMPORT_DRAFT,
		JSON.stringify({
			url: "https://git.test/project.git",
			name: "project",
			description: "",
			knotChoice,
			knotAddress: "",
			private: true,
			fetched: true
		})
	);

it("shows the private destination switch only with the preview", async () => {
	openImport(false);
	const toggle = page.getByRole("switch", { name: "Private" });
	await expect.element(toggle).not.toBeInTheDocument();
	await unmount(component!);
	component = undefined;
	openImport(true);
	await expect.element(toggle).toBeVisible();
});

it("does not publish a restored private draft while the preview is off", async () => {
	sessionStorage.setItem(
		URL_IMPORT_DRAFT,
		JSON.stringify({
			url: "https://git.test/project.git",
			name: "project",
			description: "",
			knotChoice: "knot.test",
			private: true
		})
	);
	openImport(false);
	await expect
		.element(page.getByText("This draft is unavailable. You can discard it and start again."))
		.toBeVisible();
	await expect.element(page.getByRole("button", { name: "Migrate repository" })).toBeDisabled();
});

it("offers a private import only the knots that can host it", async () => {
	restorePrivateDraft("old.test");
	openImport(true, ["old.test", "able.test"]);
	await expect.element(page.getByRole("radio", { name: "able.test" })).toBeChecked();
	await expect.element(page.getByRole("radio", { name: "old.test" })).not.toBeInTheDocument();
	await page.getByRole("switch", { name: "Private" }).click();
	await expect.element(page.getByRole("radio", { name: "old.test" })).toBeVisible();
});

it("says so when none of the knots can host a private import", async () => {
	restorePrivateDraft("old.test");
	openImport(true, ["old.test"]);
	await expect.element(page.getByText(NO_PRIVATE_KNOTS)).toBeVisible();
	await expect.element(page.getByRole("button", { name: "Migrate repository" })).toBeDisabled();
});
