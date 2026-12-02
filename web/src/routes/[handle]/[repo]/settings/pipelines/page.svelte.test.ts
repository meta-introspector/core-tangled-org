import { page } from "vitest/browser";
import { afterEach, expect, it, vi } from "vitest";
import { mount, settled, unmount } from "svelte";
import { fromStore, writable } from "svelte/store";
import { ClientResponseError } from "@atcute/client";
import { refreshAll } from "$app/navigation";
import { repo } from "#fixtures/repo.ts";
import { accessFor } from "#lib/api/access.ts";
import { declareRepo } from "#lib/api/pipelineActions.ts";
import { listSecrets } from "#lib/api/secrets.ts";
import type { PageData } from "./$types";
import Pipelines from "./+page.svelte";

vi.mock("$app/navigation", () => ({ beforeNavigate: vi.fn(), refreshAll: vi.fn() }));
vi.mock("$app/state", () => ({ page: { state: {} } }));
vi.mock("#lib/auth.svelte.ts", () => ({ getAuth: () => ({ agent: {} }) }));
vi.mock("#lib/api/preferences.ts", async (original) => ({
	...(await original<typeof import("#lib/api/preferences.ts")>()),
	getPreferences: async () => ({ spindles: [] })
}));
vi.mock("#lib/api/repoSettings.ts", () => ({ editManifest: vi.fn() }));
vi.mock("#lib/api/pipelineActions.ts", () => ({ declareRepo: vi.fn() }));
vi.mock("#lib/api/secrets.ts", () => ({ listSecrets: vi.fn(), removeSecret: vi.fn() }));

const spindle = "spindle.test";
let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	vi.resetAllMocks();
});

const openSettings = (attached: boolean) => {
	const settingsRepo: PageData["repo"] = {
		...repo,
		private: true,
		spindle: attached ? spindle : undefined,
		displayDescription: null
	};
	const initial = {
		repo: settingsRepo,
		access: accessFor("owner"),
		publicConfig: { bobbinUrl: "https://bobbin.test", primarySpindleHostname: spindle }
	} as PageData;
	const data = writable(initial);
	const latest = fromStore(data);
	vi.mocked(refreshAll).mockImplementation(async () => {
		data.set({ ...initial, repo: { ...initial.repo, spindle } });
		await settled();
	});
	component = mount(Pipelines, {
		target: document.body,
		props: {
			get data() {
				return latest.current;
			}
		}
	});
};

it("waits for a private repo's spindle declaration before listing secrets", async () => {
	const declared = Promise.withResolvers<void>();
	let ready = false;
	vi.mocked(declareRepo).mockImplementation(async () => {
		await declared.promise;
		ready = true;
	});
	vi.mocked(listSecrets).mockImplementation(async () => {
		if (!ready) throw new ClientResponseError({ status: 404, data: { error: "RepoNotFound" } });
		return [];
	});
	openSettings(false);

	await page.getByRole("radio", { name: /spindle\.test/ }).click();
	await page.getByRole("button", { name: "Save", exact: true }).click();
	await expect.poll(() => declareRepo).toHaveBeenCalledTimes(1);
	await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
	expect(listSecrets).not.toHaveBeenCalled();

	declared.resolve();
	await expect.poll(() => listSecrets).toHaveBeenCalledTimes(1);
	await expect.element(page.getByTestId("settingsEmpty")).toBeVisible();
	await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
});

it("shows a real spindle error when loading secrets", async () => {
	vi.mocked(listSecrets).mockRejectedValue(
		new ClientResponseError({ status: 503, data: { error: "ServiceUnavailable" } })
	);
	openSettings(true);

	await expect.element(page.getByRole("alert")).toBeVisible();
});
