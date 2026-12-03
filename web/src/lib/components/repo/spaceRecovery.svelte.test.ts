import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { refreshAll } from "$app/navigation";
import SpaceRecoveryFixture from "#fixtures/spaceRecovery.svelte";

const state = vi.hoisted(() => ({ replace: (_: App.Error | null) => {} }));
vi.mock("$app/navigation", () => ({ refreshAll: vi.fn() }));
vi.mock("#lib/auth.svelte.ts", () => ({ getAuth: () => ({ currentUser: {} }) }));
vi.mock("$app/state", async () => {
	const { writable, fromStore } = await import("svelte/store");
	const error = writable<App.Error | null>(null);
	const snapshot = fromStore(error);
	state.replace = error.set;
	return {
		page: {
			url: new URL("https://tangled.test/alice.test/reef"),
			params: {},
			data: {},
			get error() {
				return snapshot.current;
			},
			get status() {
				return snapshot.current?.status ?? 200;
			}
		}
	};
});

let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	vi.resetAllMocks();
	vi.useRealTimers();
});

it("shows a lasting 404 after the update retry budget expires", async () => {
	vi.useFakeTimers();
	state.replace({ status: 503, code: "SpaceUpdating", message: "updating" });
	vi.mocked(refreshAll).mockImplementation(async () =>
		state.replace({ status: 404, message: "not found" })
	);
	component = mount(SpaceRecoveryFixture, { target: document.body });
	const error = page.getByTestId("errorTitle");
	await expect.element(error).toHaveAttribute("data-status", "503");

	await vi.advanceTimersByTimeAsync(120_000);

	await expect.element(error).toHaveAttribute("data-status", "404");
});

it("keeps the updating error through a temporary 404 and then shows the repo", async () => {
	state.replace({ status: 503, code: "SpaceUpdating", message: "updating" });
	vi.mocked(refreshAll)
		.mockImplementationOnce(async () => state.replace({ status: 404, message: "not found" }))
		.mockImplementationOnce(async () => state.replace(null));
	component = mount(SpaceRecoveryFixture, { target: document.body });
	const updating = page.getByTestId("errorTitle");
	await expect.element(updating).toHaveAttribute("data-status", "503");
	await expect.poll(() => vi.mocked(refreshAll).mock.calls.length, { timeout: 3_000 }).toBe(1);
	await expect.element(updating).toHaveAttribute("data-status", "503");
	await expect.element(page.getByTestId("loadedRepo"), { timeout: 5_000 }).toBeInTheDocument();
	expect(refreshAll).toHaveBeenCalledTimes(2);
	await expect.element(updating).not.toBeInTheDocument();
});
