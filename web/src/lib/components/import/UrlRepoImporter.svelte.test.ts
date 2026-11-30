import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { AUTH_KEY } from "#lib/auth.svelte.ts";
import UrlRepoImporter, { URL_IMPORT_DRAFT } from "#lib/components/import/UrlRepoImporter.svelte";

vi.mock("$app/state", () => ({
	page: { data: {}, url: new URL("https://tangled.test/repo/migrate") }
}));

let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	sessionStorage.removeItem(URL_IMPORT_DRAFT);
});

const openImport = (canBePrivate: boolean) => {
	component = mount(UrlRepoImporter, {
		target: document.body,
		context: new Map([[AUTH_KEY, {}]]),
		props: { knots: ["knot.test"], migratorUrl: "https://migrator.test", canBePrivate }
	});
};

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
