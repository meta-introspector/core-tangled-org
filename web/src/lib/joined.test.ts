import { describe, expect, it } from "vitest";
import { joined, peek } from "#lib/joined.ts";

describe("joined", () => {
	it("hands plain values back as they are, so nothing waits on them", () => {
		expect(joined(1, "a")).toEqual([1, "a"]);
	});

	it("waits on every promise once one is pending", async () => {
		const value = joined(Promise.resolve(1), "a");

		expect(value).toBeInstanceOf(Promise);
		expect(await value).toEqual([1, "a"]);
	});

	it("rejects with the first failure", async () => {
		await expect(joined(Promise.reject(new Error("boom")), "a")).rejects.toThrow("boom");
	});
});

describe("peek", () => {
	it("hands a plain value back", () => {
		expect(peek(1)).toBe(1);
	});

	it("knows a promise's value once a join has seen it settle", async () => {
		const profile = Promise.resolve("org");

		expect(peek(profile)).toBeUndefined();
		await joined(profile, "a");
		expect(peek(profile)).toBe("org");
	});

	it("knows nothing of a promise that failed", async () => {
		const profile = Promise.reject(new Error("boom"));

		await expect(joined(profile, "a")).rejects.toThrow("boom");
		expect(peek(profile)).toBeUndefined();
	});
});
