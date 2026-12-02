import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("$app/env", () => ({ browser: true }));

const { clearActive, persistActive, seedActive } = await import("./accounts");

const alice = "did:plc:alice";

let written: string[] = [];
let active: string | null = null;
let removed: string[] = [];
let stored: string[] = [];

const on = (protocol: string) => vi.stubGlobal("location", { protocol });

beforeEach(() => {
	written = [];
	active = null;
	removed = [];
	stored = [];
	vi.stubGlobal("localStorage", {
		getItem: () => active,
		setItem: (key: string) => stored.push(key),
		removeItem: (key: string) => removed.push(key)
	});
	vi.stubGlobal("document", {
		set cookie(line: string) {
			written.push(line);
		}
	});
});

afterEach(() => {
	vi.unstubAllGlobals();
});

describe("the current account cookies", () => {
	it("are host prefixed and secure on https, and drop any plain cookies left from before", () => {
		on("https:");
		persistActive(alice, "alice.test");
		expect(written).toEqual([
			"__Host-tangled.currentDid=did%3Aplc%3Aalice; path=/; max-age=31536000; samesite=lax; secure",
			"__Host-tangled.currentHandle=alice.test; path=/; max-age=31536000; samesite=lax; secure",
			"tangled.currentDid=; path=/; max-age=0; samesite=lax; secure",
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
		active = alice;
		clearActive(alice);
		expect(removed).toEqual(["tangled.currentDid", "tangled.currentHandle"]);
		expect(written).toEqual([
			"__Host-tangled.currentDid=; path=/; max-age=0; samesite=lax; secure",
			"__Host-tangled.currentHandle=; path=/; max-age=0; samesite=lax; secure",
			"tangled.currentDid=; path=/; max-age=0; samesite=lax; secure",
			"tangled.currentHandle=; path=/; max-age=0; samesite=lax; secure"
		]);
	});

	it("are all a sign in still exchanging its code writes, so no tab hears of it yet", () => {
		on("https:");
		seedActive(alice, "alice.test");
		expect(stored).toEqual([]);
		expect(written[0]).toBe(
			"__Host-tangled.currentDid=did%3Aplc%3Aalice; path=/; max-age=31536000; samesite=lax; secure"
		);
	});

	it("leave the account another tab has made current since", () => {
		on("https:");
		active = "did:plc:bob";
		clearActive(alice);
		expect(removed).toEqual([]);
	});
});
