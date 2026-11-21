import { afterEach, expect, it, vi } from "vitest";
import { registerRefreshWorker } from "#lib/auth/registerRefreshWorker.ts";

afterEach(() => vi.unstubAllGlobals());

it("registers the refresh worker without using the HTTP cache", async () => {
	const register = vi.fn().mockResolvedValue({});
	vi.stubGlobal("navigator", { serviceWorker: { register } });
	await registerRefreshWorker();
	expect(register).toHaveBeenCalledWith("/service-worker.js", {
		type: "module",
		updateViaCache: "none"
	});
});

it.each([
	{},
	{
		get serviceWorker() {
			throw new DOMException("blocked", "SecurityError");
		}
	},
	{ serviceWorker: { register: () => Promise.reject(new Error("registration denied")) } }
])("does not break startup when registration is unavailable", async (navigator) => {
	vi.stubGlobal("navigator", navigator);
	await expect(registerRefreshWorker()).resolves.toBeUndefined();
});
