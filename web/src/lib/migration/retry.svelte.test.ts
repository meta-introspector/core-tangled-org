import { refreshAll } from "$app/navigation";
import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { AUTH_KEY } from "#lib/auth.svelte.ts";
import MigrationLanding from "#lib/components/migration/MigrationLanding.svelte";
import { importFromLiar, unmarkLiarAccount } from "#lib/migration/import.ts";
import { waitForMigration } from "#lib/migration/status.ts";

vi.mock("$app/navigation", () => ({ refreshAll: vi.fn() }));
vi.mock("#lib/migration/import.ts", { spy: true });
vi.mock("#lib/migration/status.ts", { spy: true });

let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	vi.resetAllMocks();
});

it.each(["import", "skip"])("repeats unmark but not %s after polling times out", async (choice) => {
	vi.mocked(importFromLiar).mockResolvedValue({ written: 1, skipped: 0, lostBlobs: [] });
	vi.mocked(unmarkLiarAccount).mockResolvedValue(undefined);
	vi.mocked(waitForMigration).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
	component = mount(MigrationLanding, {
		target: document.body,
		context: new Map([[AUTH_KEY, { agent: { sub: "did:plc:alice" } }]]),
		props: {
			config: {
				bobbinUrl: "https://bobbin.test",
				liarPdsUrl: "https://liar.test",
				liarMock: false
			},
			onSignOut: () => {}
		}
	});

	if (choice === "skip") {
		await page.getByRole("button", { name: "Skip migration" }).click();
		await page.getByRole("dialog").getByRole("button", { name: "Skip migration" }).click();
	} else {
		await page.getByRole("button", { name: "Start migration" }).click();
	}
	const retry = page.getByRole("button", { name: "Try again" });
	await expect.element(retry).toBeVisible();
	expect(unmarkLiarAccount).toHaveBeenCalledTimes(1);

	await retry.click();
	await expect.poll(() => refreshAll).toHaveBeenCalledOnce();
	expect(unmarkLiarAccount).toHaveBeenCalledTimes(2);
	expect(importFromLiar).toHaveBeenCalledTimes(choice === "skip" ? 0 : 1);
});
