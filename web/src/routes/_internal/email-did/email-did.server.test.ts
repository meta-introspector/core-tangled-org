import { beforeEach, describe, expect, it, vi } from "vitest";

let GET: typeof import("./+server").GET;

const config = vi.hoisted(() => ({
	emailDidUrl: "https://email-did.test",
	emailDidToken: "s3cret"
}));
vi.mock("#lib/server/config.ts", () => ({ getConfig: () => config }));

const call = (
	query: string,
	{ upstream = async () => Response.json({ "a@b.com": "did:plc:a" }) } = {}
) => {
	const fetch = vi.fn(async (_input: RequestInfo | URL, _init?: RequestInit) => upstream());
	const event = {
		url: new URL(`https://next.tangled.org/_internal/email-did${query}`),
		fetch
	} as unknown as Parameters<typeof GET>[0];
	return { res: GET(event), fetch };
};

beforeEach(async () => {
	vi.resetModules();
	({ GET } = await import("./+server"));
	Object.assign(config, { emailDidUrl: "https://email-did.test", emailDidToken: "s3cret" });
});

describe("GET /_internal/email-did", () => {
	it("asks the worker with its token and only the emails", async () => {
		const { res, fetch } = call("?emails=a%40b.com&emails=a%2Bb%40c.com&other=x");
		const response = await res;
		expect(response.headers.get("cache-control")).toBe("no-store");
		await expect(response.json()).resolves.toEqual({ "a@b.com": "did:plc:a" });
		const [input, init] = fetch.mock.calls[0];
		expect(String(input)).toBe("https://email-did.test/?emails=a%40b.com&emails=a%2Bb%40c.com");
		expect(new Headers(init?.headers).get("authorization")).toBe("Bearer s3cret");
	});

	it.each([
		["no worker url", { emailDidUrl: "" }],
		["no token", { emailDidToken: "" }]
	])("answers {} without calling anything when there is %s", async (_, override) => {
		Object.assign(config, override);
		const { res, fetch } = call("?emails=a%40b.com");
		await expect((await res).json()).resolves.toEqual({});
		expect(fetch).not.toHaveBeenCalled();
	});

	it.each([
		[
			"the worker refuses",
			async () => Response.json({ error: "unauthorized" }, { status: 401 })
		],
		[
			"the worker is unreachable",
			async () => {
				throw new TypeError("fetch failed");
			}
		]
	])("answers {} when %s", async (_, upstream) => {
		const { res } = call("?emails=a%40b.com", { upstream });
		const out = await res;
		expect(out.status).toBe(200);
		await expect(out.json()).resolves.toEqual({});
	});

	it("skips the worker for empty params", async () => {
		const { res, fetch } = call("");
		await expect((await res).json()).resolves.toEqual({});
		expect(fetch).not.toHaveBeenCalled();
	});
});
