import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";
import { DELETE, POST } from "./+server";

vi.mock("#lib/server/config.ts", () => ({
	getConfig: () => ({ bobbinUrl: "https://bobbin.test" })
}));

const issuedAt = Math.floor(Date.now() / 1000);
const expiresAt = issuedAt + 7 * 24 * 3600;
const viewer = [
	{ alg: "ES256K" },
	{ sub: "did:plc:alice", iat: issuedAt, exp: expiresAt, scope: "org.tangled.viewer" }
]
	.map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
	.concat("sig")
	.join(".");

const bobbin = vi.fn<Fetch>();

beforeEach(() => {
	bobbin
		.mockReset()
		.mockImplementation(async () =>
			Response.json(
				{ token: viewer, expiresAt: new Date(expiresAt * 1000).toISOString() },
				{ headers: { "cache-control": "no-store" } }
			)
		);
});

const call = async (
	handler: typeof POST | typeof DELETE,
	init: RequestInit & { origin?: string } = {}
) => {
	const { origin = "https://tangled.test", ...rest } = init;
	const url = new URL(`${origin}/_internal/viewer`);
	const cookies = { set: vi.fn(), delete: vi.fn() };
	const event = { url, request: new Request(url, rest), cookies, fetch: bobbin };
	const response = await handler(event as unknown as Parameters<typeof POST>[0]);
	return { response, cookies };
};

const sameOrigin = { "sec-fetch-site": "same-origin", "content-type": "application/json" };
const post = (headers: Record<string, string> = sameOrigin, origin?: string) =>
	call(POST, { method: "POST", headers, body: JSON.stringify({ token: "pds-token" }), origin });

describe("POST /_internal/viewer", () => {
	it("trades the pds token for a viewer cookie", async () => {
		const { response, cookies } = await post();
		const [url, init] = bobbin.mock.calls[0];
		expect(String(url)).toBe("https://bobbin.test/xrpc/org.tangled.temp.viewer.createToken");
		expect(new Headers(init?.headers).get("authorization")).toBe("Bearer pds-token");
		expect(cookies.set).toHaveBeenCalledWith(
			"__Host-tangled.viewer",
			viewer,
			expect.objectContaining({ httpOnly: true, secure: true, sameSite: "lax", path: "/" })
		);
		const maxAge = cookies.set.mock.calls[0][2].maxAge;
		expect(maxAge).toBeGreaterThan(7 * 24 * 3600 - 60);
		expect(maxAge).toBeLessThanOrEqual(7 * 24 * 3600);
		expect(response.headers.get("cache-control")).toBe("no-store");
		expect(await response.json()).toEqual({
			did: "did:plc:alice",
			issuedAt: issuedAt * 1000,
			expiresAt: expiresAt * 1000
		});
	});

	it("leaves secure and the host prefix off on plain http", async () => {
		const { cookies } = await post(
			{ origin: "http://127.0.0.1:5173", "content-type": "application/json" },
			"http://127.0.0.1:5173"
		);
		expect(cookies.set.mock.calls[0][0]).toBe("tangled.viewer");
		expect(cookies.set.mock.calls[0][2].secure).toBe(false);
	});

	it.each([
		["another site", { "sec-fetch-site": "cross-site", "content-type": "application/json" }],
		["another origin", { origin: "https://evil.test", "content-type": "application/json" }],
		["a form", { "sec-fetch-site": "same-origin", "content-type": "text/plain" }],
		["no content type", { "sec-fetch-site": "same-origin" }]
	])("refuses %s", async (_, headers) => {
		const { response, cookies } = await post(headers);
		expect(response.status).toBe(403);
		expect(bobbin).not.toHaveBeenCalled();
		expect(cookies.set).not.toHaveBeenCalled();
	});

	it("passes bobbin's refusal on and sets nothing", async () => {
		bobbin.mockResolvedValue(
			Response.json(
				{ error: "MethodNotImplemented", message: "no signing key" },
				{ status: 501 }
			)
		);
		const { response, cookies } = await post();
		expect(response.status).toBe(501);
		expect(cookies.set).not.toHaveBeenCalled();
	});
});

describe("DELETE /_internal/viewer", () => {
	it("clears the cookie", async () => {
		const { response, cookies } = await call(DELETE, { method: "DELETE", headers: sameOrigin });
		expect(response.status).toBe(200);
		expect(cookies.delete).toHaveBeenCalledWith(
			"__Host-tangled.viewer",
			expect.objectContaining({ path: "/" })
		);
	});

	it("refuses one that isn't json", async () => {
		const { response, cookies } = await call(DELETE, {
			method: "DELETE",
			headers: { "sec-fetch-site": "same-origin" }
		});
		expect(response.status).toBe(403);
		expect(cookies.delete).not.toHaveBeenCalled();
	});
});
