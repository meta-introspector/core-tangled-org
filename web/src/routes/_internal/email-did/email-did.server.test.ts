import { beforeEach, describe, expect, it, vi } from "vitest";
import { GET } from "./+server";
import { CURRENT_DID_KEY } from "#lib/auth/accounts.ts";

const config = vi.hoisted(() => ({
	emailDidUrl: "https://email-did.test",
	emailDidToken: "s3cret"
}));
vi.mock("#lib/server/config.ts", () => ({ getConfig: () => config }));

const call = (
	query: string,
	{
		did = "did:plc:alice" as string | null,
		upstream = async () => Response.json({ "a@b.com": "did:plc:a" })
	} = {}
) => {
	const fetch = vi.fn(async (_input: RequestInfo | URL, _init?: RequestInit) => upstream());
	const event = {
		url: new URL(`https://next.tangled.org/_internal/email-did${query}`),
		cookies: {
			get: (key: string) => (key === CURRENT_DID_KEY ? (did ?? undefined) : undefined)
		},
		fetch
	} as unknown as Parameters<typeof GET>[0];
	return { res: GET(event), fetch };
};

beforeEach(() =>
	Object.assign(config, { emailDidUrl: "https://email-did.test", emailDidToken: "s3cret" })
);

describe("GET /_internal/email-did", () => {
	it.each([
		["anonymous callers", null],
		["a session cookie that is not a did", "not-a-did"]
	])("rejects %s without calling the worker", async (_, did) => {
		const { res, fetch } = call("?emails=a%40b.com", { did });
		expect((await res).status).toBe(401);
		expect(fetch).not.toHaveBeenCalled();
	});

	it("asks the worker with its token and only the emails", async () => {
		const { res, fetch } = call("?emails=a%40b.com&emails=a%2Bb%40c.com&other=x");
		await expect((await res).json()).resolves.toEqual({ "a@b.com": "did:plc:a" });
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
