import { describe, expect, it, vi } from "vitest";
import { POST } from "./+server";

const submit = vi.hoisted(() => vi.fn(async () => ({ success: true })));
vi.mock("#lib/server/indexnow.ts", async (original) => ({
	...(await original<typeof import("#lib/server/indexnow.ts")>()),
	submitToIndexNow: submit
}));

const call = (status: number, path = "/alice.test/core") => {
	submit.mockClear();
	const fetch = vi.fn(async () => new Response(null, { status }));
	const url = new URL("https://tangled.org/_internal/indexnow");
	const request = new Request(url, {
		method: "POST",
		headers: {
			"sec-fetch-site": "same-origin",
			"content-type": "application/json"
		},
		body: JSON.stringify({ urls: [new URL(path, url).href] })
	});
	const event = {
		request,
		url,
		fetch,
		cookies: { get: () => undefined }
	} as unknown as Parameters<typeof POST>[0];
	return { fetch, response: POST(event) };
};

describe("indexnow submissions", () => {
	it.each([404, 403, 302, 500])(
		"does not submit when the anonymous read gets %i",
		async (status) => {
			await call(status).response;
			expect(submit).not.toHaveBeenCalled();
		}
	);

	it("checks the public route without credentials before submitting its url", async () => {
		const { fetch, response } = call(200);
		await response;
		expect(fetch).toHaveBeenCalledWith(new URL("https://tangled.org/alice.test/core"), {
			method: "HEAD",
			credentials: "omit",
			redirect: "manual"
		});
		expect(submit).toHaveBeenCalledWith(["https://tangled.org/alice.test/core"]);
	});
});
