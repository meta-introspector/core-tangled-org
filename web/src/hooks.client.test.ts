import { expect, it, vi } from "vitest";
import * as hooks from "./hooks.client.ts";

it("keeps a streamed repo update distinct from a client exception", async () => {
	const body = {
		status: 503,
		code: "SpaceUpdating",
		message: "Access to this repository is changing. Try again in a moment."
	};
	const event = {
		url: new URL("https://tangled.test/alice.test/reef"),
		params: {},
		route: { id: "/[handle]/[repo]" as const }
	};
	expect(await hooks.handleError({ kind: "unknown", error: body, event })).toEqual(body);
	const missing = { ...body, status: 404 };
	const log = vi.spyOn(console, "error").mockImplementation(() => {});
	try {
		expect(await hooks.handleError({ kind: "unknown", error: missing, event })).toBeUndefined();
		expect(log).toHaveBeenCalledWith(missing);
	} finally {
		log.mockRestore();
	}
});
