import { describe, expect, test, vi } from "vitest";
import type { HandleResolver } from "@atcute/identity-resolver";
import { FallbackHandleResolver, handleResolverUrls } from "#lib/auth/handleResolver.ts";

const answering = (did: string): HandleResolver => ({
	resolve: vi.fn(async () => did as `did:plc:${string}`)
});

const refusing = (message: string): HandleResolver => ({
	resolve: vi.fn(async () => {
		throw new Error(message);
	})
});

describe("handleResolverUrls", () => {
	test.each([
		[undefined, ["https://public.api.bsky.app"]],
		["", ["https://public.api.bsky.app"]],
		["https://pds.test/", ["https://pds.test"]],
		["https://tranquil.test, https://pds.test/", ["https://tranquil.test", "https://pds.test"]]
	])("reads %j", (raw, expected) => {
		expect(handleResolverUrls(raw, "https://public.api.bsky.app")).toEqual(expected);
	});
});

describe("FallbackHandleResolver", () => {
	test("takes the first answer without asking the rest", async () => {
		const later = answering("did:plc:later");
		const resolver = new FallbackHandleResolver([answering("did:plc:first"), later]);
		expect(await resolver.resolve("org.tranquil.test")).toBe("did:plc:first");
		expect(later.resolve).not.toHaveBeenCalled();
	});

	test("falls back when an earlier resolver can't resolve the handle", async () => {
		const resolver = new FallbackHandleResolver([
			refusing("HandleNotFound"),
			answering("did:plc:alice")
		]);
		expect(await resolver.resolve("alice.pds.test")).toBe("did:plc:alice");
	});

	test("throws the last failure when nobody can resolve it", async () => {
		const resolver = new FallbackHandleResolver([refusing("first"), refusing("last")]);
		await expect(resolver.resolve("nobody.test")).rejects.toThrow("last");
	});

	test("stops on an aborted signal", async () => {
		const controller = new AbortController();
		controller.abort();
		const later = answering("did:plc:later");
		const resolver = new FallbackHandleResolver([refusing("aborted"), later]);
		await expect(
			resolver.resolve("org.tranquil.test", { signal: controller.signal })
		).rejects.toThrow("aborted");
		expect(later.resolve).not.toHaveBeenCalled();
	});
});
