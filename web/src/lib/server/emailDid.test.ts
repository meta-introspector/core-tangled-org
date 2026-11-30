import { afterEach, describe, expect, it, vi } from "vitest";
import { resolveEmailToDid } from "#email-did";
import { createEmailDidResolver } from "#lib/server/emailDid.ts";

const getRequestEvent = vi.hoisted(() => vi.fn());
vi.mock("$app/server", () => ({ getRequestEvent }));
vi.mock("#lib/server/config.ts", () => ({
	getConfig: () => ({ emailDidUrl: "https://worker.test", emailDidToken: "secret" })
}));

const resolver = (limit?: number) => createEmailDidResolver("https://worker.test", "secret", limit);
const emailsFrom = (input: URL | RequestInfo) =>
	new URL(String(input)).searchParams.getAll("emails");
const workerResponse = (body: Record<string, string | null>) =>
	Response.json(body, { headers: { "x-email-did-authoritative-misses": "1" } });

const alice = "alice@example.com";
const bob = "bob@example.com";
const carol = "carol@example.com";
const hits = (input: URL | RequestInfo) =>
	workerResponse(Object.fromEntries(emailsFrom(input).map((email) => [email, "did:plc:a"])));

afterEach(() => vi.useRealTimers());

describe("server email-to-did lookup", () => {
	it("uses the request fetch rather than the universal load fetch during SSR", async () => {
		const fetch = vi.fn(async (_input: URL | RequestInfo, _init?: RequestInit) =>
			workerResponse({ [alice]: "did:plc:a" })
		);
		const universalFetch = vi.fn();
		getRequestEvent.mockReturnValue({ fetch });
		await expect(resolveEmailToDid(universalFetch, [alice])).resolves.toEqual(
			new Map([[alice, "did:plc:a"]])
		);
		expect(fetch).toHaveBeenCalledWith("https://worker.test/?emails=alice%40example.com", {
			credentials: "omit",
			headers: { authorization: "Bearer secret" },
			signal: expect.any(AbortSignal)
		});
		expect(universalFetch).not.toHaveBeenCalled();
	});

	it("coalesces mixed-case overlaps and batches only newly missing keys", async () => {
		const first = Promise.withResolvers<Response>();
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		fetch.mockImplementationOnce(() => first.promise);
		const resolve = resolver();
		const one = resolve(fetch, [alice, bob, alice.toUpperCase()]);
		const two = resolve(fetch, [alice.toUpperCase(), carol]);
		expect(fetch.mock.calls.map(([input]) => emailsFrom(input))).toEqual([
			[alice, bob],
			[carol]
		]);
		first.resolve(workerResponse({ [alice]: "did:plc:a", [bob]: null }));
		await expect(one).resolves.toEqual(
			new Map([
				[alice, "did:plc:a"],
				[alice.toUpperCase(), "did:plc:a"]
			])
		);
		await expect(two).resolves.toEqual(
			new Map([
				[alice.toUpperCase(), "did:plc:a"],
				[carol, "did:plc:a"]
			])
		);
	});

	it("caches authoritative misses for less time than hits", async () => {
		vi.useFakeTimers();
		const fetch = vi.fn(async (input: URL | RequestInfo) =>
			workerResponse(
				Object.fromEntries(
					emailsFrom(input).map((email) => [email, email === alice ? "did:plc:a" : null])
				)
			)
		);
		const resolve = resolver();
		await resolve(fetch, [alice, bob]);
		await expect(resolve(fetch, [alice.toUpperCase(), bob])).resolves.toEqual(
			new Map([[alice.toUpperCase(), "did:plc:a"]])
		);
		expect(fetch).toHaveBeenCalledTimes(1);
		vi.advanceTimersByTime(10_000);
		await resolve(fetch, [alice, bob]);
		vi.advanceTimersByTime(50_000);
		await resolve(fetch, [alice]);
		expect(fetch.mock.calls.map(([input]) => emailsFrom(input))).toEqual([
			[alice, bob],
			[bob],
			[alice]
		]);
	});

	it.each([
		() => Response.json({ [alice]: null }),
		() => workerResponse({}),
		() => new Response("bad json"),
		() => new Response(null, { status: 503 }),
		() => {
			throw new DOMException("timed out", "TimeoutError");
		},
		() => {
			throw new TypeError("offline");
		}
	])("retries uncertain misses and failures", async (failure) => {
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		fetch.mockImplementationOnce(async () => failure());
		const resolve = resolver();
		await expect(resolve(fetch, [alice])).resolves.toEqual(new Map());
		await expect(resolve(fetch, [alice])).resolves.toEqual(new Map([[alice, "did:plc:a"]]));
		expect(fetch).toHaveBeenCalledTimes(2);
	});

	it("evicts the least recently used entry, not the oldest insertion", async () => {
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		const resolve = resolver(2);
		await resolve(fetch, [alice, bob]);
		await resolve(fetch, [alice]);
		await resolve(fetch, [carol]);
		await resolve(fetch, [alice, bob]);
		expect(fetch.mock.calls.map(([input]) => emailsFrom(input))).toEqual([
			[alice, bob],
			[carol],
			[bob]
		]);
	});

	it("skips reserved, non-email and oversized normalized keys", async () => {
		const max = `${"İ".repeat(170)}@x`;
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		const got = await resolver()(fetch, ["__primary:a@b", "no-at", max, `${max}y`]);
		expect(got).toEqual(new Map([[max, "did:plc:a"]]));
		expect(emailsFrom(fetch.mock.calls[0][0])).toEqual([max.toLowerCase()]);
	});

	it("resolves without caching when capacity is zero", async () => {
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		const resolve = resolver(0);
		await resolve(fetch, [alice]);
		await expect(resolve(fetch, [alice])).resolves.toEqual(new Map([[alice, "did:plc:a"]]));
		expect(fetch).toHaveBeenCalledTimes(2);
	});

	it("resolves overflow without dropping keys or displacing tracked requests", async () => {
		const first = Promise.withResolvers<Response>();
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		fetch.mockImplementationOnce(() => first.promise);
		const resolve = resolver(1);
		const one = resolve(fetch, [alice]);
		const two = resolve(fetch, [alice, bob]);
		expect(fetch.mock.calls.map(([input]) => emailsFrom(input))).toEqual([[alice], [bob]]);
		first.resolve(workerResponse({ [alice]: "did:plc:a" }));
		await one;
		expect(await two).toEqual(
			new Map([
				[alice, "did:plc:a"],
				[bob, "did:plc:a"]
			])
		);
	});

	it("bounds key count and worker query size", async () => {
		const fetch = vi.fn(async (input: URL | RequestInfo) => hits(input));
		const resolve = resolver();
		const many = Array.from({ length: 300 }, (_, i) => `${i}@example.com`);
		const long = Array.from({ length: 250 }, (_, i) => `${i}${"é".repeat(100)}@example.com`);
		expect((await resolve(fetch, many)).size).toBe(250);
		expect((await resolve(fetch, long)).size).toBeLessThan(250);
		expect(new URL(String(fetch.mock.calls[1][0])).search.length).toBeLessThanOrEqual(8_192);
	});
});
