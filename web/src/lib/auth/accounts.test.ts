import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("$app/env", () => ({ browser: true }));

const { clearActive, persistActive } = await import("./accounts");

const alice = "did:plc:alice";

let written: string[] = [];

const on = (protocol: string) => vi.stubGlobal("location", { protocol });

beforeEach(() => {
	written = [];
	vi.stubGlobal("localStorage", { setItem: () => {}, removeItem: () => {} });
	vi.stubGlobal("document", {
		set cookie(line: string) {
			written.push(line);
		}
	});
});

afterEach(() => {
	vi.unstubAllGlobals();
});

const named = (name: string) => written.filter((line) => line.startsWith(`${name}=`));

describe("the current account cookies", () => {
	it("are host prefixed and secure on https", () => {
		on("https:");
		persistActive(alice, "alice.test");
		expect(named("__Host-tangled.currentDid")).toEqual([
			"__Host-tangled.currentDid=did%3Aplc%3Aalice; path=/; max-age=31536000; samesite=lax; secure"
		]);
		expect(named("__Host-tangled.currentHandle")).toEqual([
			"__Host-tangled.currentHandle=alice.test; path=/; max-age=31536000; samesite=lax; secure"
		]);
	});

	it("drop the plain ones a sign in from before the prefix left, on https", () => {
		on("https:");
		persistActive(alice, "alice.test");
		expect(named("tangled.currentDid")).toEqual([
			"tangled.currentDid=; path=/; max-age=0; samesite=lax; secure"
		]);
		expect(named("tangled.currentHandle")).toEqual([
			"tangled.currentHandle=; path=/; max-age=0; samesite=lax; secure"
		]);
	});

	it("keep the plain names on plain http, where the prefix can't be set", () => {
		on("http:");
		persistActive(alice, "alice.test");
		expect(written).toEqual([
			"tangled.currentDid=did%3Aplc%3Aalice; path=/; max-age=31536000; samesite=lax",
			"tangled.currentHandle=alice.test; path=/; max-age=31536000; samesite=lax"
		]);
	});

	it("both go at sign out on https", () => {
		on("https:");
		clearActive();
		expect(written).toEqual([
			"__Host-tangled.currentDid=; path=/; max-age=0; samesite=lax; secure",
			"__Host-tangled.currentHandle=; path=/; max-age=0; samesite=lax; secure",
			"tangled.currentDid=; path=/; max-age=0; samesite=lax; secure",
			"tangled.currentHandle=; path=/; max-age=0; samesite=lax; secure"
		]);
	});
});
