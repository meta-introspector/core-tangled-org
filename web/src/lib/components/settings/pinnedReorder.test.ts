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
	// 10px gaps between a short, a tall and a short card
	const slots = [
		{ top: 0, height: 50 },
		{ top: 60, height: 100 },
		{ top: 170, height: 30 }
	];
	const shifts = (from: number, to: number) =>
		slots.map((_, index) => shiftFor(index, from, to, slots));

	it("moves the passed cards by the dragged card's height plus the gap", () => {
		expect(shifts(0, 2)).toEqual([0, -60, -60]);
		expect(shifts(1, 0)).toEqual([110, 0, 0]);
		expect(shifts(2, 0)).toEqual([40, 40, 0]);
	});

	it("leaves everything in place when the drag has not moved", () => {
		expect(shifts(1, 1)).toEqual([0, 0, 0]);
	});
});
