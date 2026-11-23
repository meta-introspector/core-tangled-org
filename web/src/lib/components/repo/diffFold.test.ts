import { describe, expect, it } from "vitest";
import { cookieDiffFold, foldsByDefault } from "#lib/components/repo/diffFold.ts";

const cookies = (stored: string | undefined) => ({ get: () => stored });

describe("cookieDiffFold", () => {
	it("reads a stored fold", () => {
		expect(cookieDiffFold(cookies("expanded"))).toBe("expanded");
		expect(cookieDiffFold(cookies("collapsed"))).toBe("collapsed");
	});

	it("ignores a value it does not know", () => {
		expect(cookieDiffFold(cookies("sideways"))).toBeUndefined();
		expect(cookieDiffFold(cookies(undefined))).toBeUndefined();
	});
});

describe("foldsByDefault", () => {
	const file = (name: string, insertions = 1, deletions = 0) => ({
		name,
		stat: { insertions, deletions }
	});

	it("folds a lockfile by its basename", () => {
		expect(foldsByDefault(file("pnpm-lock.yaml"))).toBe(true);
		expect(foldsByDefault(file("nested/deeper/yarn.lock"))).toBe(true);
	});

	it("leaves a file that only ends in a lockfile name alone", () => {
		expect(foldsByDefault(file("src/pnpm-lock.yaml.ts"))).toBe(false);
	});

	it("folds a file past the change threshold", () => {
		expect(foldsByDefault(file("src/big.ts", 900, 100))).toBe(false);
		expect(foldsByDefault(file("src/big.ts", 901, 100))).toBe(true);
	});
});
