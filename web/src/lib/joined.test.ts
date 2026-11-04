import { describe, expect, it } from "vitest";
import { joined } from "#lib/joined.ts";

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
