import { describe, expect, it } from "vitest";
import { dropIndex, shiftFor } from "#lib/components/settings/pinnedReorder.ts";

describe("dropIndex", () => {
	const centers = [50, 150, 250];

	it("picks the nearest slot", () => {
		expect(dropIndex(centers, 40)).toBe(0);
		expect(dropIndex(centers, 190)).toBe(1);
		expect(dropIndex(centers, 400)).toBe(2);
		expect(dropIndex(centers, -90)).toBe(0);
	});

	it("handles an empty list", () => {
		expect(dropIndex([], 10)).toBe(0);
	});
});

describe("shiftFor", () => {
	it("moves the cards the dragged one passes", () => {
		expect([0, 1, 2, 3].map((i) => shiftFor(i, 0, 2, 10))).toEqual([0, -10, -10, 0]);
		expect([0, 1, 2, 3].map((i) => shiftFor(i, 3, 1, 10))).toEqual([0, 10, 10, 0]);
	});

	it("leaves everything in place when the drag has not moved", () => {
		expect([0, 1, 2].map((i) => shiftFor(i, 1, 1, 10))).toEqual([0, 0, 0]);
	});
});
