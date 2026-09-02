import { describe, expect, it, vi } from "vitest";
import { GET } from "./+server";
import { CURRENT_DID_KEY } from "$lib/auth/accounts";

const event = (
	url: string,
	opts: { kv?: { get: (key: string) => Promise<string | null> }; did?: string | null } = {}
) => {
	const { kv, did = "did:plc:alice" } = opts;
	return {
		url: new URL(url),
		platform: kv ? { env: { EMAIL_DID: { get: kv.get } } } : {},
		cookies: {
			get: (key: string) => (key === CURRENT_DID_KEY ? (did ?? undefined) : undefined)
		}
	} as unknown as Parameters<typeof GET>[0];
};

describe("GET /_internal/email-did", () => {
	it("rejects anonymous callers without touching kv", async () => {
		const get = vi.fn(async (_key: string) => "did:plc:alice");
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=alice%40example.com", {
				kv: { get },
				did: null
			})
		);
		expect(res.status).toBe(401);
		expect(get).not.toHaveBeenCalled();
	});

	it("rejects a session cookie that is not a did", async () => {
		const get = vi.fn(async (_key: string) => "did:plc:alice");
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=alice%40example.com", {
				kv: { get },
				did: "not-a-did"
			})
		);
		expect(res.status).toBe(401);
		expect(get).not.toHaveBeenCalled();
	});

	it("resolves emails through kv with lowercased keys", async () => {
		const get = vi.fn(async (key: string) =>
			key === "alice@example.com" ? "did:plc:alice" : null
		);
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=Alice%40Example.com", {
				kv: { get }
			})
		);
		expect(get).toHaveBeenCalledWith("alice@example.com");
		await expect(res.json()).resolves.toEqual({ "Alice@Example.com": "did:plc:alice" });
	});

	it("maps missing keys to null", async () => {
		const get = vi.fn(async () => null);
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=nobody%40example.com", {
				kv: { get }
			})
		);
		await expect(res.json()).resolves.toEqual({ "nobody@example.com": null });
	});

	it("keeps a plus-address round-trip through query decoding", async () => {
		const get = vi.fn(async (key: string) =>
			key === "a+b@example.com" ? "did:plc:plus" : null
		);
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=a%2Bb%40example.com", {
				kv: { get }
			})
		);
		expect(get).toHaveBeenCalledWith("a+b@example.com");
		await expect(res.json()).resolves.toEqual({ "a+b@example.com": "did:plc:plus" });
	});

	it("answers an empty map without kv (adapter-node dev)", async () => {
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=alice%40example.com")
		);
		expect(res.status).toBe(200);
		await expect(res.json()).resolves.toEqual({});
	});

	it("answers an empty map for empty params", async () => {
		const get = vi.fn(async () => null);
		const res = await GET(event("http://localhost/_internal/email-did", { kv: { get } }));
		expect(get).not.toHaveBeenCalled();
		await expect(res.json()).resolves.toEqual({});
	});

	it("reads a mixed-case duplicate email once and answers every case", async () => {
		const get = vi.fn(async (key: string) => (key === "a@b.com" ? "did:plc:a" : null));
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=a%40b.com&emails=A%40B.com", {
				kv: { get }
			})
		);
		expect(get).toHaveBeenCalledTimes(1);
		expect(get).toHaveBeenCalledWith("a@b.com");
		await expect(res.json()).resolves.toEqual({
			"a@b.com": "did:plc:a",
			"A@B.com": "did:plc:a"
		});
	});

	it("answers null for a kv error instead of failing the batch", async () => {
		const get = vi.fn(async () => {
			throw new Error("kv down");
		});
		const res = await GET(
			event("http://localhost/_internal/email-did?emails=a%40b.com&emails=c%40b.com", {
				kv: { get }
			})
		);
		expect(res.status).toBe(200);
		await expect(res.json()).resolves.toEqual({ "a@b.com": null, "c@b.com": null });
	});
});
