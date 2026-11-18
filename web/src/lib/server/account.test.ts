import { describe, expect, it } from "vitest";
import { currentAccount } from "#lib/server/account.ts";

const alice = "did:plc:alice";
const bob = "did:plc:bob";

const on = (origin: string, cookies: Record<string, string>, headers: HeadersInit = {}) =>
	currentAccount({
		cookies: { get: (name: string) => cookies[name] },
		url: new URL(origin),
		request: new Request(origin, { headers })
	} as unknown as Parameters<typeof currentAccount>[0]);

describe("the current account", () => {
	it("comes from the host prefixed cookies on https", () => {
		const cookies = {
			"__Host-tangled.currentDid": alice,
			"__Host-tangled.currentHandle": "alice.test"
		};
		expect(on("https://tangled.test/", cookies)).toEqual({ did: alice, handle: "alice.test" });
	});

	it("isn't a plain cookie a sibling subdomain set next to the host prefixed one", () => {
		const cookies = {
			"__Host-tangled.currentDid": alice,
			"__Host-tangled.currentHandle": "alice.test",
			"tangled.currentDid": bob,
			"tangled.currentHandle": "bob.test"
		};
		expect(on("https://tangled.test/", cookies)).toEqual({ did: alice, handle: "alice.test" });
	});

	it("isn't read from a plain cookie alone on https", () => {
		const cookies = { "tangled.currentDid": bob, "tangled.currentHandle": "bob.test" };
		expect(on("https://tangled.test/", cookies)).toBeNull();
	});

	it("isn't read from a plain cookie behind a proxy that ended tls", () => {
		const cookies = { "tangled.currentDid": bob };
		expect(on("http://tangled.test/", cookies, { "x-forwarded-proto": "https" })).toBeNull();
	});

	it("comes from the plain cookies on plain http", () => {
		const cookies = { "tangled.currentDid": alice, "tangled.currentHandle": "alice.test" };
		expect(on("http://127.0.0.1:5173/", cookies)).toEqual({ did: alice, handle: "alice.test" });
	});

	it("falls back to the did for a missing handle", () => {
		expect(on("https://tangled.test/", { "__Host-tangled.currentDid": alice })).toEqual({
			did: alice,
			handle: alice
		});
	});
});
